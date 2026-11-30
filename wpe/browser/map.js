// map.js: `web map` — what the page can reach, listed with nothing sent: its links, its forms (with
// the parameters each takes), its frames and hints, what it loaded, and with --probe what its
// scripts would do when each thing on it is clicked, typed into or submitted (browser.c seals the
// network first: every request is held and dropped, every navigation stopped, devtools.js records
// them). Runs in the browser's own world (AGENT_WORLD: the page's DOM, none of its variables); put
// in the page once as globalThis.__wpeMap by browser.c, which then calls
//   static(o, data)     the map of the page as it is (data: the developer tools' records)
//   prepare(o, data)    a probe begins: what it reads first, what it will try (their count)
//   click(o)            o.i: the i-th thing tried (clicked, typed into, submitted, changed)
//   after(o)            what it did here (an address of its own, links shown); put back
//   finish(o, data)     the map with what the network and the browser saw (data)
// Each map is "COUNT\tFORMAT\tSUMMARY\n" and the map as text, JSON or XML (o.format).
(function () {
    "use strict";

    const CLICKABLE = "a[href], a[onclick], button, input[type=button], input[type=submit], input[type=image], summary, " +
        "[role=button], [role=link], [role=tab], [role=menuitem], [role=menuitemcheckbox], [role=menuitemradio], [role=option], " +
        "[role=switch], [role=treeitem], [role=checkbox], [onclick], [onmousedown], [onmouseup], [onpointerdown], [data-href], " +
        "[data-url], [data-link], [tabindex]:not([tabindex='-1'])";
    // what an agent's probe leaves alone unless told (--risky): its scripts may forget the session
    // in this browser (cookies, storage) although nothing reaches the site
    const RISKY = /\b(log\s*-?\s*out|sign\s*-?\s*out|log\s*off|sign\s*off)\b|로그아웃|탈퇴|unsubscribe|deactivate|delete\s+(my\s+)?account|close\s+(my\s+)?account/i;
    // a GET link that does something on the site (vote, delete, sign out): an agent that follows
    // links to read had better not follow it
    const ACTION = /(?:^|[^a-z])(log-?out|sign-?out|log-?off|delete|remove|vote|upvote|downvote|flag|unflag|hide|unhide|unsubscribe|deactivate)(?:$|[^a-z])/i;
    const TEXTLIKE = new Set(["text", "search", "email", "url", "tel", "password", "number", ""]);
    const FIELD_KEYS = ["placeholder", "pattern", "min", "max", "step", "autocomplete", "inputMode"];
    const SKIP_HEADERS = /^(accept|accept-language|accept-encoding|user-agent|referer|origin|cookie|content-length|connection|host|sec-.*|upgrade-insecure-requests|priority|pragma|cache-control|te|dnt)$/i;
    const CATEGORIES = ["navigation", "request", "resource", "other"];

    let state = null;           // the probe's
    let rootsCache = null;

    // ── small things ─────────────────────────────────────────────────────────────────────────

    function clean(text, max) {
        text = String(text == null ? "" : text).replace(/\s+/g, " ").trim();
        return max && text.length > max ? text.slice(0, max - 1) + "…" : text;
    }

    function parse(url, base) {
        try {
            return new URL(url, base || document.baseURI);
        } catch (e) {
            return null;
        }
    }

    function abs(url, base) {
        const u = parse(url, base);
        return u ? u.href : null;
    }

    function http(url) {
        return /^(https?|wss?):/i.test(url || "");
    }

    function sameOrigin(url) {
        const u = parse(url);
        return !!u && u.origin === location.origin;
    }

    function withoutHash(url) {
        return String(url || "").split("#")[0];
    }

    function sleep(ms) {
        return new Promise(done => setTimeout(done, ms));
    }

    async function waitFor(test, ms) {
        const end = Date.now() + ms;
        while (!test() && Date.now() < end)
            await sleep(25);
        return test();
    }

    // the documents to look in: the page, its open shadow roots, its frames of the same origin
    function roots() {
        if (rootsCache)
            return rootsCache;
        const out = [], seen = new Set();
        const visit = (root, frame) => {
            if (!root || seen.has(root))
                return;
            seen.add(root);
            out.push({ root, frame });
            let elements;
            try {
                elements = root.querySelectorAll("*");
            } catch (e) {
                return;
            }
            for (const el of elements) {
                if (el.shadowRoot)
                    visit(el.shadowRoot, frame);
                if (el.tagName === "IFRAME" || el.tagName === "FRAME") {
                    let doc = null;
                    try {
                        doc = el.contentDocument;
                    } catch (e) { }
                    if (doc && doc.documentElement)
                        visit(doc, (frame ? frame + " > " : "") + selectorOf(el));
                }
            }
        };
        visit(document, "");
        rootsCache = out;
        return out;
    }

    function all(selector) {
        const out = [];
        for (const { root } of roots()) {
            try {
                for (const el of root.querySelectorAll(selector))
                    out.push(el);
            } catch (e) { }
        }
        return out;
    }

    function frameOf(el) {
        const doc = el.ownerDocument;
        if (doc === document)
            return "";
        const found = roots().find(r => r.root === doc);
        return found ? found.frame : "a frame";
    }

    function cssIdent(text) {
        return /^[A-Za-z_][\w-]*$/.test(text);
    }

    function selectorOf(el) {
        if (!el || el.nodeType !== 1)
            return "";
        const parts = [];
        for (let e = el, depth = 0; e && e.nodeType === 1 && depth < 5; e = e.parentElement, depth++) {
            const tag = e.tagName.toLowerCase();
            if (e.id && cssIdent(e.id)) {
                let unique = false;
                try {
                    unique = e.getRootNode().querySelectorAll("#" + e.id).length === 1;
                } catch (x) { }
                if (unique) {
                    parts.unshift(tag + "#" + e.id);
                    break;
                }
            }
            let part = tag;
            const classes = [...e.classList].filter(c => cssIdent(c) && c.length < 32).slice(0, 2);
            if (classes.length)
                part += "." + classes.join(".");
            const parent = e.parentElement;
            if (parent) {
                const same = [...parent.children].filter(c => c.tagName === e.tagName);
                if (same.length > 1)
                    part += ":nth-of-type(" + (same.indexOf(e) + 1) + ")";
            }
            parts.unshift(part);
            if (tag === "body")
                break;
        }
        return parts.join(" > ");
    }

    function labelOf(el) {
        if (!el || !el.getAttribute)
            return "";
        if (el.tagName === "FORM") {
            const legend = el.querySelector("legend, h1, h2, h3, h4");
            const submit = [...el.elements].find(isSubmitter);
            return clean(el.getAttribute("aria-label") || el.getAttribute("title") || el.getAttribute("name") || (legend && legend.textContent)
                         || (submit && (submit.value || submit.textContent)) || "", 80);
        }
        let text = el.getAttribute("aria-label") || "";
        if (!text && el.tagName === "INPUT")
            text = el.type === "submit" || el.type === "button" ? el.value : el.placeholder || el.name || "";
        if (!text)
            text = el.innerText || el.textContent || "";
        if (!clean(text))
            text = el.title || el.alt || "";
        if (!clean(text) && el.querySelector) {
            const img = el.querySelector("img[alt], svg[aria-label], [title]");
            if (img)
                text = img.getAttribute("alt") || img.getAttribute("aria-label") || img.getAttribute("title") || "";
        }
        return clean(text, 80);
    }

    function visible(el) {
        try {
            if (el.checkVisibility && !el.checkVisibility({ checkVisibilityCSS: true }))
                return false;
            const r = el.getBoundingClientRect();
            return r.width > 0 && r.height > 0;
        } catch (e) {
            return false;
        }
    }

    function fromOf(el) {
        const from = { tag: el.tagName.toLowerCase(), selector: selectorOf(el) };
        const text = labelOf(el);
        if (text)
            from.text = text;
        const frame = frameOf(el);
        if (frame)
            from.frame = frame;
        try {
            if (el.getRootNode() instanceof ShadowRoot)
                from.shadow = true;
        } catch (e) { }
        if (!visible(el) && !el.closest("head"))
            from.hidden = true;
        return from;
    }

    function fieldLabel(el) {
        let text = "";
        try {
            if (el.labels && el.labels.length)
                text = [...el.labels].map(l => l.innerText || l.textContent).join(" ");
        } catch (e) { }
        if (!clean(text))
            text = el.getAttribute("aria-label") || "";
        const by = el.getAttribute("aria-labelledby");
        if (!clean(text) && by) {
            text = by.split(/\s+/).map(id => {
                const target = el.ownerDocument.getElementById(id);
                return target ? target.textContent : "";
            }).join(" ");
        }
        if (!clean(text))
            text = el.title || "";
        return clean(text, 60);
    }

    function utf8(bytes) {
        try {
            return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
        } catch (e) {
            return null;
        }
    }

    // a base64 body as text when it is UTF-8 text, else null
    function bodyText(base64) {
        try {
            const raw = atob(base64);
            const bytes = new Uint8Array(raw.length);
            for (let i = 0; i < raw.length; i++)
                bytes[i] = raw.charCodeAt(i);
            const text = utf8(bytes);
            return text !== null && !/[\u0000-\u0008\u000e-\u001f]/.test(text) ? text : null;
        } catch (e) {
            return null;
        }
    }

    function headerOf(headers, name) {
        for (const key in headers || {}) {
            if (key.toLowerCase() === name)
                return headers[key];
        }
        return "";
    }

    // the headers that say something of the request (not the ones every request has)
    function telling(headers) {
        const out = {};
        let any = false;
        for (const key in headers || {}) {
            if (!SKIP_HEADERS.test(key)) {
                out[key] = headers[key];
                any = true;
            }
        }
        return any ? out : null;
    }

    // ── the entries ──────────────────────────────────────────────────────────────────────────
    // {category, kind, method, url, state, from, ...}; one per address and way (the same link
    // twice: count, alsoFrom)

    function Collector() {
        this.list = [];
        this.byKey = new Map();
    }

    Collector.prototype.add = function (e) {
        const body = e.body ? e.body.template || e.body.text || e.body.base64 || "" : "";
        const key = [e.category, e.kind, e.method || "", e.url, body].join("\u0001");
        const had = this.byKey.get(key);
        if (had) {
            had.count = (had.count || 1) + 1;
            const from = e.trigger || e.from;
            if (from && (had.alsoFrom || []).length < 3) {
                had.alsoFrom = had.alsoFrom || [];
                had.alsoFrom.push(from);
            }
            if (had.state === "declared" && e.state && e.state !== "declared")
                had.state = e.state;
            return had;
        }
        this.byKey.set(key, e);
        this.list.push(e);
        return e;
    };

    function entry(category, kind, method, url, state, el, extra) {
        const e = { category, kind, method, url, state };
        if (el)
            e.from = fromOf(el);
        return Object.assign(e, extra || {});
    }

    // ── forms and their fields ───────────────────────────────────────────────────────────────

    function isSubmitter(el) {
        const type = (el.getAttribute("type") || (el.tagName === "BUTTON" ? "submit" : "")).toLowerCase();
        return (el.tagName === "BUTTON" && type === "submit") || (el.tagName === "INPUT" && (type === "submit" || type === "image"));
    }

    function fieldsOf(form) {
        const out = [], radios = new Map();
        for (const el of form.elements) {
            const tag = el.tagName;
            if (tag === "FIELDSET" || tag === "OBJECT" || tag === "OUTPUT")
                continue;
            const type = tag === "SELECT" ? (el.multiple ? "select-multiple" : "select") : tag === "TEXTAREA" ? "textarea" : (el.type || "text").toLowerCase();
            if (tag === "BUTTON" || ["submit", "image", "reset", "button"].includes(type) || !el.name || el.disabled)
                continue;
            if (type === "radio") {
                let group = radios.get(el.name);
                if (!group) {
                    group = { name: el.name, type: "radio", options: [], source: selectorOf(el) };
                    radios.set(el.name, group);
                    out.push(group);
                }
                group.options.push({ value: el.value, text: fieldLabel(el) });
                if (el.checked)
                    group.value = el.value;
                if (el.required)
                    group.required = true;
                continue;
            }
            const f = { name: el.name, type, source: selectorOf(el) };
            if (el.required)
                f.required = true;
            if (type === "hidden") {
                f.value = el.value;
                f.fixed = true;
            } else if (type === "checkbox") {
                f.value = el.value;
                if (el.checked)
                    f.checked = true;
            } else if (tag === "SELECT") {
                f.options = [...el.options].slice(0, 50).map(o => ({ value: o.value, text: clean(o.text, 40) }));
                if (el.options.length > 50)
                    f.moreOptions = el.options.length - 50;
                f.value = el.value;
            } else if (type === "file") {
                if (el.accept)
                    f.accept = el.accept;
                if (el.multiple)
                    f.multiple = true;
            } else if (el.value)
                f.value = el.value;
            for (const k of FIELD_KEYS) {
                const v = el.getAttribute(k === "inputMode" ? "inputmode" : k);
                if (v)
                    f[k] = v;
            }
            if (el.maxLength > 0)
                f.maxlength = el.maxLength;
            if (el.minLength > 0)
                f.minlength = el.minLength;
            if (el.readOnly)
                f.readonly = true;
            const label = fieldLabel(el);
            if (label)
                f.label = label;
            try {
                if (el.list && el.list.options)
                    f.suggestions = [...el.list.options].slice(0, 20).map(o => o.value);
            } catch (e) { }
            out.push(f);
        }
        return out;
    }

    function enc(text) {
        return encodeURIComponent(text).replace(/%20/g, "+");
    }

    function valueTemplate(p) {
        return p.fixed ? enc(p.value || "") : "{" + p.name + "}";
    }

    function formParams(fields, where) {
        return fields.map(f => Object.assign({ in: where }, f));
    }

    function formEntries(form, add) {
        const method = (form.getAttribute("method") || "get").toLowerCase();
        if (method === "dialog")
            return;
        const fields = fieldsOf(form);
        const variants = new Map();
        const variant = submitter => {
            const v = {
                action: submitter && submitter.hasAttribute("formaction") ? submitter.formAction : form.action,
                method: (submitter && submitter.hasAttribute("formmethod") ? submitter.formMethod : method).toUpperCase(),
                enctype: submitter && submitter.hasAttribute("formenctype") ? submitter.formEnctype : form.enctype,
            };
            const key = v.action + " " + v.method + " " + v.enctype;
            if (!variants.has(key))
                variants.set(key, Object.assign(v, { submitters: [] }));
            if (submitter)
                variants.get(key).submitters.push(submitter);
        };
        variant(null);
        for (const el of form.elements) {
            if (isSubmitter(el))
                variant(el);
        }
        for (const v of variants.values()) {
            const params = formParams(fields, v.method === "GET" ? "query" : "body");
            for (const s of v.submitters) {
                if (s.name)
                    params.push({ name: s.name, in: v.method === "GET" ? "query" : "body", type: "submit", value: s.value, fixed: true,
                                  optional: true, source: selectorOf(s) });
            }
            const extra = { params, form: selectorOf(form) };
            if (form.target && form.target !== "_self")
                extra.target = form.target;
            if (v.submitters.length)
                extra.submitters = v.submitters.slice(0, 5).map(s => ({ selector: selectorOf(s), text: labelOf(s) }));
            let url = v.action;
            if (v.method === "GET") {
                const base = withoutHash(v.action).split("?")[0];
                const query = params.filter(p => p.type !== "file").map(p => enc(p.name) + "=" + valueTemplate(p)).join("&");
                url = base;
                extra.template = base + (query ? "?" + query : "");
            } else {
                const multipart = /multipart/i.test(v.enctype);
                extra.body = { mime: v.enctype, template: multipart
                    ? params.map(p => p.name + (p.type === "file" ? "=<file>" : "=" + valueTemplate(p))).join("; ")
                    : params.filter(p => p.type !== "file").map(p => enc(p.name) + "=" + valueTemplate(p)).join(/text\/plain/i.test(v.enctype) ? "\r\n" : "&") };
            }
            add(entry("navigation", "form", v.method, url, "declared", form, extra));
        }
    }

    // ── what the page declares and loaded ────────────────────────────────────────────────────

    const RESOURCE_RELS = { stylesheet: "stylesheet", icon: "icon", "apple-touch-icon": "icon", "mask-icon": "icon", manifest: "manifest",
                            preload: "preload", modulepreload: "preload", prefetch: "prefetch", prerender: "prefetch",
                            preconnect: "preconnect", "dns-prefetch": "dns-prefetch" };
    const PAGE_RELS = ["canonical", "alternate", "next", "prev", "previous", "author", "help", "license", "search", "amphtml", "home", "index", "up"];

    function perfEntries() {
        const map = new Map();
        try {
            for (const p of performance.getEntriesByType("resource"))
                map.set(p.name, p);
        } catch (e) { }
        return map;
    }

    function recordCategory(type) {
        type = String(type || "").toLowerCase();
        if (/^(xhr|fetch|beacon|ping|websocket|eventsource|sync)$/.test(type))
            return ["request", type];
        if (type === "document")
            return ["navigation", "document"];
        return ["resource", type || "other"];
    }

    function collect(records) {
        rootsCache = null;
        const c = new Collector();
        const add = e => c.add(e);
        const page = withoutHash(location.href);

        for (const a of all("a[href], area[href]")) {
            const raw = a.getAttribute("href") || "";
            if (/^\s*javascript:/i.test(raw))
                continue;
            const href = a.href;
            const u = parse(href);
            if (!u)
                continue;
            if (/^(mailto|tel|sms):$/.test(u.protocol)) {
                add(entry("other", u.protocol.slice(0, -1), null, href, "declared", a));
                continue;
            }
            if (withoutHash(href) === page && (u.hash || raw.trim().startsWith("#")))
                continue; // a place in this page
            const extra = {};
            if (a.target && a.target !== "_self")
                extra.target = a.target;
            const rel = a.getAttribute("rel");
            if (rel)
                extra.rel = rel;
            if (a.hasAttribute("download"))
                extra.download = a.getAttribute("download") || true;
            const e = add(entry("navigation", a.hasAttribute("download") ? "download" : a.tagName === "AREA" ? "area" : "link", "GET", href, "declared", a, extra));
            const does = ACTION.exec(decodeURIComponent(u.pathname + " " + u.search.replace(/[=&?]/g, " "))) || ACTION.exec(labelOf(a));
            if (does && sameOrigin(href))
                e.action = does[1].toLowerCase();
            const ping = a.getAttribute("ping");
            if (ping) {
                for (const p of ping.trim().split(/\s+/)) {
                    const target = abs(p, a.baseURI);
                    if (target)
                        add(entry("request", "ping", "POST", target, "declared", a, { note: "sent when the link is followed", body: { mime: "text/ping", text: "PING" } }));
                }
            }
        }
        for (const form of all("form"))
            formEntries(form, add);
        for (const f of all("iframe[src], frame[src]")) {
            const src = abs(f.getAttribute("src"), f.baseURI);
            if (src && http(src))
                add(entry("navigation", "iframe", "GET", src, "loaded", f));
        }
        for (const el of all("embed[src], object[data]")) {
            const src = abs(el.getAttribute("src") || el.getAttribute("data"), el.baseURI);
            if (src)
                add(entry("resource", el.tagName.toLowerCase(), "GET", src, "declared", el));
        }
        for (const link of all("link[href]")) {
            const href = abs(link.getAttribute("href"), link.baseURI);
            if (!href)
                continue;
            for (const rel of (link.getAttribute("rel") || "").toLowerCase().split(/\s+/)) {
                if (RESOURCE_RELS[rel]) {
                    const kind = RESOURCE_RELS[rel];
                    const hint = /^(preload|prefetch|preconnect|dns-prefetch)$/.test(kind);
                    const extra = link.getAttribute("as") ? { as: link.getAttribute("as") } : {};
                    const p = !hint || kind === "preload" || kind === "prefetch" ? perfEntries().get(href) : null;
                    const e = add(entry(kind === "prefetch" ? "navigation" : "resource", kind, hint && kind !== "preload" && kind !== "prefetch" ? null : "GET",
                                        kind === "preconnect" || kind === "dns-prefetch" ? (parse(href) || {}).origin || href : href,
                                        p ? "loaded" : hint ? "hint" : "declared", link, extra));
                    if (p && (p.transferSize || p.encodedBodySize))
                        e.size = p.transferSize || p.encodedBodySize;
                } else if (PAGE_RELS.includes(rel)) {
                    const extra = {};
                    if (link.hreflang)
                        extra.hreflang = link.hreflang;
                    if (link.type)
                        extra.type = link.type;
                    add(entry("navigation", rel === "previous" ? "prev" : rel, "GET", href, "declared", link, extra));
                }
            }
        }
        for (const meta of all("meta[http-equiv]")) {
            if (meta.httpEquiv.toLowerCase() !== "refresh")
                continue;
            const m = /^\s*(\d+)\s*[;,]?\s*(?:url\s*=\s*)?['"]?([^'"]*)/i.exec(meta.content || "");
            if (m && m[2])
                add(entry("navigation", "refresh", "GET", abs(m[2]), "declared", meta, { delay: +m[1] }));
        }
        for (const el of all("[data-href], [data-url], [data-link]")) {
            const raw = el.getAttribute("data-href") || el.getAttribute("data-url") || el.getAttribute("data-link");
            const u = abs(raw, el.baseURI);
            if (u && http(u))
                add(entry("navigation", "data-attribute", "GET", u, "mentioned", el));
        }
        for (const el of all("[onclick], [onmousedown], [onmouseup]")) {
            const code = [el.getAttribute("onclick"), el.getAttribute("onmousedown"), el.getAttribute("onmouseup")].join(";");
            const re = /(?:location(?:\.href)?\s*=|location\.(?:assign|replace)\s*\(|window\.open\s*\(|\.href\s*=)\s*['"`]([^'"`]+)['"`]/g;
            for (let m; (m = re.exec(code));) {
                const u = abs(m[1], el.baseURI);
                if (u && http(u))
                    add(entry("navigation", "onclick", "GET", u, "mentioned", el));
            }
        }

        // resources: what the DOM names, then what the page loaded (the developer tools' records
        // when they are on, else what the page's Performance timeline lists)
        const perf = perfEntries();
        const resource = (el, url, kind, extra) => {
            if (!url || !http(url))
                return;
            const p = perf.get(url);
            let st = p ? "loaded" : "declared";
            if (extra && extra.state) {
                st = extra.state;
                delete extra.state;
            }
            const e = add(entry("resource", kind, "GET", url, st, el, extra));
            if (p && !e.size && (p.transferSize || p.encodedBodySize))
                e.size = p.transferSize || p.encodedBodySize;
            if (p && p.responseStatus)
                e.status = p.responseStatus;
        };
        for (const s of all("script[src]"))
            resource(s, s.src, "script", s.type === "module" ? { module: true } : null);
        for (const img of all("img")) {
            const url = img.currentSrc || img.src;
            const lazy = img.loading === "lazy" && !img.complete;
            resource(img, url, "image", lazy ? { state: "lazy" } : img.complete ? { state: perf.has(url) || img.naturalWidth ? "loaded" : "declared" } : null);
        }
        for (const el of all("video[src], audio[src], source[src], track[src], video[poster], input[type=image][src]")) {
            const url = abs(el.getAttribute("src") || el.getAttribute("poster"), el.baseURI);
            resource(el, url, el.tagName === "INPUT" ? "image" : el.tagName === "TRACK" ? "track" : "media");
        }
        const urls = new Set(c.list.map(e => e.url));
        const resources = new Map();
        for (const e of c.list) {
            if (e.category === "resource" && !resources.has(e.url))
                resources.set(e.url, e);
        }
        for (const r of records || []) {
            if (!r.url || r.url.startsWith("data:") || r.url.startsWith("blob:"))
                continue;
            const [category, kind] = recordCategory(r.type);
            if (category === "navigation" && withoutHash(r.url) === page)
                continue; // the page itself
            const extra = { record: r.id };
            if (r.status)
                extra.status = r.status;
            if (r.mime)
                extra.mime = r.mime;
            if (r.size)
                extra.size = r.size;
            if (r.failed)
                extra.failed = r.failed;
            if (r.postData && (r.postData.text || r.postData.mimeType))
                extra.body = r.postData.encoding === "base64" ? { mime: r.postData.mimeType, base64: r.postData.text } : { mime: r.postData.mimeType, text: r.postData.text };
            const st = r.failed ? "failed" : r.done ? "loaded" : "loading";
            const known = category === "resource" ? resources.get(r.url) : null;
            if (known) {
                Object.assign(known, extra, { state: st });
                continue;
            }
            add(entry(category, category === "navigation" ? "iframe" : kind, r.method || "GET", r.url, st, null, extra));
        }
        if (!records || !records.length) {
            for (const [url, p] of perf) {
                if (urls.has(url) || !http(url))
                    continue;
                const t = p.initiatorType;
                const extra = {};
                if (p.transferSize || p.encodedBodySize)
                    extra.size = p.transferSize || p.encodedBodySize;
                if (p.responseStatus)
                    extra.status = p.responseStatus;
                if (t === "fetch" || t === "xmlhttprequest" || t === "beacon")
                    add(entry("request", t === "xmlhttprequest" ? "xhr" : t, null, url, "loaded", null,
                              Object.assign(extra, { note: "method not known (web devtools on, before the page loads, records it)" })));
                else if (t === "iframe")
                    add(entry("navigation", "iframe", "GET", url, "loaded", null, extra));
                else {
                    const kind = t === "link" || t === "css" ? (/\.(woff2?|ttf|otf)(\?|$)/i.test(url) ? "font" : /\.css(\?|$)/i.test(url) ? "stylesheet"
                        : /\.(png|jpe?g|gif|webp|avif|svg|ico)(\?|$)/i.test(url) ? "image" : t) : t === "img" ? "image" : t;
                    add(entry("resource", kind || "other", "GET", url, "loaded", null, extra));
                }
            }
        }
        return c;
    }

    // ── the probe: the things to try ─────────────────────────────────────────────────────────

    // what makes things alike (the cards of a list): their tag, role, classes and parent's; one with
    // an id is itself, and so is one with no class (its text tells it apart)
    function signatureOf(el) {
        if (el.id)
            return "#" + el.id;
        const classes = [...el.classList].filter(c => !/active|selected|hover|focus|open|current|show|hidden|disabled/i.test(c)).sort().join(".");
        const parent = el.parentElement;
        return [el.tagName, el.getAttribute("role") || "", classes || "text:" + labelOf(el),
                parent ? parent.tagName + "." + [...parent.classList].sort().join(".") : ""].join("|");
    }

    function realHref(a) {
        const raw = (a.getAttribute("href") || "").trim();
        return raw && !raw.startsWith("#") && !/^javascript:/i.test(raw);
    }

    function risky(el) {
        const text = [labelOf(el), el.id, el.className && el.className.baseVal === undefined ? el.className : "", el.getAttribute("href") || "",
                      el.getAttribute("name") || "", el.value || ""].join(" ");
        return RISKY.test(text);
    }

    function suggestive(el) {
        const text = [el.type, el.name, el.id, el.placeholder, el.getAttribute("role"), el.getAttribute("aria-autocomplete"), el.getAttribute("list")].join(" ");
        return el.type === "search" || /combobox|search|query|keyword|\bq\b|검색|autocomplete|list/i.test(text);
    }

    function candidates(o) {
        const out = [], skipped = [], seen = new Set(), similar = new Map();
        const take = (el, action, extra) => {
            if (seen.has(el))
                return;
            seen.add(el);
            if (!o.risky && risky(el)) {
                skipped.push({ why: "risky", from: fromOf(el) });
                return;
            }
            const sig = action + "|" + signatureOf(el);
            const n = (similar.get(sig) || 0) + 1;
            similar.set(sig, n);
            if (n > o.similar && action !== "submit") {
                skipped.push({ why: "similar", from: fromOf(el) });
                return;
            }
            out.push(Object.assign({ el, action }, extra || {}));
        };
        // forms first (what they send, with their fields filled), then what is typed into
        for (const form of all("form")) {
            if ((form.getAttribute("method") || "").toLowerCase() === "dialog")
                continue;
            const submitters = [...form.elements].filter(isSubmitter);
            if (!submitters.length)
                take(form, "submit", { form });
            const variants = new Set();
            for (const s of submitters) {
                const key = (s.formAction || "") + (s.formMethod || "") + (s.formEnctype || "") + (s.name ? s.name + "=" + s.value : "");
                if (variants.has(key))
                    continue;
                variants.add(key);
                if (!s.disabled)
                    take(s, "submit", { form, submitter: s });
            }
        }
        for (const el of all("input, textarea")) {
            const type = (el.type || "text").toLowerCase();
            if ((TEXTLIKE.has(type) || el.tagName === "TEXTAREA") && !el.disabled && !el.readOnly && visible(el) && (suggestive(el) || !el.form))
                take(el, "type");
        }
        for (const el of all("select")) {
            if (!el.form && !el.disabled && el.options.length > 1 && visible(el))
                take(el, "change");
        }
        const clickable = [];
        for (const el of all(CLICKABLE)) {
            if (el.disabled || !visible(el))
                continue;
            if (el.tagName === "A" && realHref(el) && !el.hasAttribute("onclick") && !el.hasAttribute("onmousedown"))
                continue; // its address is listed already
            if (el.form && isSubmitter(el))
                continue;
            if (el.tagName === "INPUT" && !["button", "submit", "image"].includes(el.type))
                continue;
            clickable.push(el);
        }
        // what only its pointer says is clickable: the outermost such element
        let looked = 0;
        for (const { root } of roots()) {
            const body = root.body || root;
            if (!body.querySelectorAll)
                continue;
            for (const el of body.querySelectorAll("div, span, li, img, svg, td, tr, p, i, label, h1, h2, h3, h4, section, article")) {
                if (++looked > 4000)
                    break;
                if (seen.has(el) || clickable.includes(el))
                    continue;
                let style;
                try {
                    style = getComputedStyle(el);
                } catch (e) {
                    continue;
                }
                if (style.cursor !== "pointer")
                    continue;
                const parent = el.parentElement;
                if (parent && getComputedStyle(parent).cursor === "pointer")
                    continue;
                if (el.closest("a[href], button") || !visible(el))
                    continue;
                clickable.push(el);
            }
        }
        for (const el of clickable)
            take(el, "click");
        return { list: out, skipped };
    }

    // ── values for the fields: a mark of the probe's in each, found again in what would be sent ──

    function randomLetters(n) {
        let s = "";
        for (let i = 0; i < n; i++)
            s += "bcdfghjkmnpqrstvwxz"[Math.floor(Math.random() * 19)];
        return s;
    }

    function patternTest(pattern, value) {
        try {
            return new RegExp("^(?:" + pattern + ")$", "v").test(value);
        } catch (e) {
            try {
                return new RegExp("^(?:" + pattern + ")$", "u").test(value);
            } catch (x) {
                return true;
            }
        }
    }

    // [value, mark] for an input: the mark is what to look for in the requests (null: none)
    function markFor(el) {
        const st = state;
        const type = (el.type || "text").toLowerCase();
        const i = ++st.marks;
        const mark = st.base + i + "x";
        if (type === "email")
            return [mark + "@example.com", mark];
        if (type === "url")
            return ["https://example.com/" + mark, mark];
        if (type === "tel") {
            const digits = "0107" + String(3000 + i).padStart(4, "0");
            return [digits, digits];
        }
        if (type === "number" || type === "range") {
            const min = el.min !== "" ? +el.min : NaN, max = el.max !== "" ? +el.max : NaN;
            let v = 7300 + i;
            if (!isNaN(max) && v > max)
                v = !isNaN(min) ? Math.floor((min + max) / 2) : max;
            if (!isNaN(min) && v < min)
                v = min;
            return [String(v), String(v).length >= 3 ? String(v) : null];
        }
        if (/^(date|time|month|week|datetime-local|color|file|checkbox|radio|hidden|range)$/.test(type))
            return [null, null];
        let v = mark;
        if (el.minLength > v.length)
            v += "x".repeat(el.minLength - v.length);
        if (el.maxLength > 0 && v.length > el.maxLength)
            v = v.slice(0, el.maxLength);
        const pattern = el.getAttribute("pattern");
        if (pattern && !patternTest(pattern, v)) {
            const tries = [mark.toUpperCase(), String(73000 + i), "A" + (73000 + i), mark.replace(/x$/, ""), "Qq" + (7300 + i) + "!a"];
            const fit = tries.find(t => patternTest(pattern, t));
            if (!fit)
                return [null, null];
            v = fit;
        }
        return [v, v.length >= 4 ? v : null];
    }

    function setValue(el, value, changed) {
        changed.push({ el, prop: "value", old: el.value });
        el.value = value;
        try {
            el.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, inputType: "insertText", data: value }));
        } catch (e) {
            el.dispatchEvent(new Event("input", { bubbles: true }));
        }
        el.dispatchEvent(new Event("change", { bubbles: true }));
    }

    // fill what is empty in a form (or one field) with the probe's marks; what can be filled says
    // where it came from (sentinels: mark → field)
    function fill(fields, step) {
        const radiosDone = new Set();
        for (const el of fields) {
            const tag = el.tagName;
            const type = (el.type || "").toLowerCase();
            if (!el.name && step.action !== "type" || el.disabled || el.readOnly || type === "hidden")
                continue;
            if (tag === "SELECT") {
                if (!el.value || el.required) {
                    const option = [...el.options].find(o => o.value && !o.disabled);
                    if (option && option.value !== el.value) {
                        step.changed.push({ el, prop: "value", old: el.value });
                        el.value = option.value;
                        el.dispatchEvent(new Event("change", { bubbles: true }));
                    }
                }
                if (el.value && el.value.length >= 3)
                    step.marks[el.value] = { field: el.name || selectorOf(el), selector: selectorOf(el), kind: "option" };
                continue;
            }
            if (type === "checkbox") {
                if (el.required && !el.checked) {
                    step.changed.push({ el, prop: "checked", old: el.checked });
                    el.checked = true;
                }
                continue;
            }
            if (type === "radio") {
                if (radiosDone.has(el.name))
                    continue;
                radiosDone.add(el.name);
                const group = [...(el.form ? el.form.elements : [el])].filter(r => r.type === "radio" && r.name === el.name);
                if (!group.some(r => r.checked) && group.some(r => r.required)) {
                    step.changed.push({ el: group[0], prop: "checked", old: false });
                    group[0].checked = true;
                }
                continue;
            }
            if (el.value && step.action !== "type")
                continue; // what the page put there goes as it is
            const [value, mark] = markFor(el);
            if (value === null) {
                if (el.required && !el.value)
                    step.needs.push({ field: el.name || selectorOf(el), type, pattern: el.getAttribute("pattern") || undefined });
                continue;
            }
            try {
                el.focus({ preventScroll: true });
            } catch (e) { }
            try {
                el.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: value.slice(-1) }));
            } catch (e) { }
            setValue(el, value, step.changed);
            try {
                el.dispatchEvent(new KeyboardEvent("keyup", { bubbles: true, key: value.slice(-1) }));
            } catch (e) { }
            if (mark)
                step.marks[mark] = { field: el.name || el.id || selectorOf(el), selector: selectorOf(el), label: fieldLabel(el) || undefined, value };
        }
    }

    function press(el) {
        let x = 0, y = 0;
        try {
            const r = el.getBoundingClientRect();
            x = r.left + r.width / 2;
            y = r.top + r.height / 2;
        } catch (e) { }
        const base = { bubbles: true, cancelable: true, composed: true, view: window, clientX: x, clientY: y, button: 0 };
        const pointer = Object.assign({ pointerId: 1, pointerType: "mouse", isPrimary: true }, base);
        const fire = (Kind, type, init) => {
            try {
                el.dispatchEvent(new Kind(type, init));
            } catch (e) { }
        };
        fire(PointerEvent, "pointerover", pointer);
        fire(MouseEvent, "mouseover", base);
        fire(PointerEvent, "pointerdown", Object.assign({ buttons: 1 }, pointer));
        fire(MouseEvent, "mousedown", Object.assign({ buttons: 1 }, base));
        try {
            el.focus({ preventScroll: true });
        } catch (e) { }
        fire(PointerEvent, "pointerup", pointer);
        fire(MouseEvent, "mouseup", base);
        if (typeof el.click === "function")
            el.click();
        else
            fire(MouseEvent, "click", base);
    }

    function escape() {
        const target = document.activeElement || document.body;
        try {
            target.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, key: "Escape", code: "Escape", keyCode: 27 }));
            target.dispatchEvent(new KeyboardEvent("keyup", { bubbles: true, cancelable: true, key: "Escape", code: "Escape", keyCode: 27 }));
        } catch (e) { }
        try {
            if (document.activeElement && document.activeElement.blur)
                document.activeElement.blur();
        } catch (e) { }
    }

    function restoreFields(changed) {
        for (let i = changed.length - 1; i >= 0; i--) {
            const c = changed[i];
            try {
                c.el[c.prop] = c.old;
            } catch (e) { }
        }
    }

    function storageOf(area) {
        const out = [];
        try {
            for (let i = 0; i < area.length; i++) {
                const key = area.key(i);
                out.push([key, area.getItem(key)]);
            }
        } catch (e) {
            return null;
        }
        return out;
    }

    function storageBack(area, saved) {
        if (!saved)
            return false;
        try {
            const now = storageOf(area);
            if (now && JSON.stringify(now) === JSON.stringify(saved))
                return false;
            area.clear();
            for (const [k, v] of saved)
                area.setItem(k, v);
            return true;
        } catch (e) {
            return false;
        }
    }

    // ── the probe's steps ────────────────────────────────────────────────────────────────────

    function prepare(o, data) {
        const statics = collect(data && data.records);
        const { list, skipped } = candidates(o);
        state = {
            o, statics, list, skipped, steps: [], current: null, marks: 0, base: "q" + randomLetters(4), mutations: 0,
            start: location.href, title: document.title, scroll: [scrollX, scrollY],
            storage: { local: storageOf(localStorage), session: storageOf(sessionStorage) },
            links: new Set(all("a[href]").map(a => a.href)),
        };
        try {
            state.observer = new MutationObserver(records => { state.mutations += records.length; });
            state.observer.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true });
        } catch (e) { }
        // what the page's own form submission carries, and whether its scripts took it over
        window.addEventListener("formdata", e => {
            if (state && state.current) {
                const form = e.target;
                state.current.formData = [...e.formData].slice(0, 200).map(([k, v]) => typeof v === "string" ? [k, v]
                    : [k, { file: v.name || "", size: v.size, type: v.type }]);
                if (!state.current.form && form && form.tagName === "FORM")
                    state.current.form = { selector: selectorOf(form), enctype: form.enctype, method: (form.method || "get").toUpperCase() };
            }
        }, true);
        window.addEventListener("submit", e => {
            if (state && state.current)
                state.current.submitted = e.defaultPrevented ? "taken over by its script" : "submitted";
        }, false);
        window.addEventListener("invalid", e => {
            if (state && state.current) {
                const t = e.target;
                state.current.invalid.push({ field: t.name || selectorOf(t), message: t.validationMessage || "" });
            }
        }, true);
        return String(list.length);
    }

    function click(o) {
        const st = state;
        const c = st && st.list[o.i - 1];
        if (!c)
            return JSON.stringify({ error: "nothing to try as " + o.i });
        const step = { i: o.i, action: c.action, from: fromOf(c.submitter || c.el), urlBefore: location.href,
                       mutationsBefore: st.mutations, marks: {}, changed: [], needs: [], invalid: [] };
        if (c.form)
            step.form = { selector: selectorOf(c.form), enctype: c.submitter && c.submitter.hasAttribute("formenctype") ? c.submitter.formEnctype : c.form.enctype,
                          method: ((c.submitter && c.submitter.hasAttribute("formmethod") ? c.submitter.formMethod : c.form.method) || "get").toUpperCase() };
        st.current = step;
        try {
            if (c.action === "submit") {
                fill([...c.form.elements], step);
                if (c.form.requestSubmit)
                    c.form.requestSubmit(c.submitter || undefined);
                else if (c.submitter)
                    c.submitter.click();
                else
                    c.form.submit();
            } else if (c.action === "type")
                fill([c.el], step);
            else if (c.action === "change") {
                const next = [...c.el.options].findIndex((opt, k) => k !== c.el.selectedIndex && !opt.disabled);
                if (next >= 0) {
                    step.changed.push({ el: c.el, prop: "selectedIndex", old: c.el.selectedIndex });
                    c.el.selectedIndex = next;
                    c.el.dispatchEvent(new Event("input", { bubbles: true }));
                    c.el.dispatchEvent(new Event("change", { bubbles: true }));
                    if (c.el.value && c.el.value.length >= 3)
                        step.marks[c.el.value] = { field: c.el.name || selectorOf(c.el), selector: selectorOf(c.el), kind: "option" };
                }
            } else
                press(c.el);
        } catch (e) {
            step.error = String(e && e.message || e);
        }
        return JSON.stringify({ i: o.i, action: c.action, what: step.from.text || step.from.selector });
    }

    async function after(o) {
        const st = state;
        const step = st && st.current;
        if (!step)
            return "{}";
        if (location.href !== step.urlBefore) {
            step.route = location.href;
            step.how = o.pushed ? "pushState" : "replaceState";
        }
        rootsCache = null;
        const revealed = [];
        for (const a of all("a[href]")) {
            const h = a.href;
            if (h && !st.links.has(h) && realHref(a)) {
                st.links.add(h);
                if (revealed.length < 200)
                    revealed.push({ url: h, from: fromOf(a) });
            }
        }
        step.revealed = revealed;
        step.mutations = st.mutations - step.mutationsBefore;
        if (step.route) {
            if (step.how === "pushState") {
                history.back();
                await waitFor(() => location.href === step.urlBefore, 800);
            }
            if (location.href !== step.urlBefore) {
                try {
                    history.replaceState(history.state, "", step.urlBefore);
                } catch (e) { }
            }
            step.back = location.href === step.urlBefore;
        }
        escape();
        restoreFields(step.changed);
        delete step.changed;
        st.steps.push(step);
        st.current = null;
        return JSON.stringify({ i: step.i, route: step.route || null, revealed: revealed.length, mutations: step.mutations });
    }

    // ── what the probe saw, as entries ───────────────────────────────────────────────────────

    function triggerOf(step) {
        if (!step)
            return { step: 0, action: "background", text: "the page by itself (a timer, a socket: no click)" };
        return Object.assign({ step: step.i, action: step.action }, step.from);
    }

    function navKind(nav, step) {
        if (nav.newWindow)
            return "new-window";
        if (nav.type === "form-submitted" || nav.type === "form-resubmitted")
            return "form-submit";
        if (nav.type === "link-clicked")
            return step && step.action === "click" && step.from.tag !== "a" ? "click-navigation" : "link-navigation";
        if (nav.type === "reload")
            return "reload";
        if (nav.type === "back-forward")
            return "history";
        return "script-navigation";
    }

    function formBody(entries, enctype) {
        if (/multipart/i.test(enctype || ""))
            return entries.map(([k, v]) => k + "=" + (typeof v === "string" ? v : v.file ? "<file " + v.file + ">" : "<file>")).join("; ");
        if (/text\/plain/i.test(enctype || ""))
            return entries.map(([k, v]) => k + "=" + (typeof v === "string" ? v : "")).join("\r\n");
        return entries.map(([k, v]) => enc(k) + "=" + enc(typeof v === "string" ? v : "")).join("&");
    }

    function itemKind(item) {
        const d = item.destination;
        if (item.type === "websocket")
            return ["request", "websocket"];
        if (item.type === "message")
            return ["request", "websocket-message"];
        if (item.kind === "sync")
            return ["request", "sync-xhr"];
        if (item.kind === "ping")
            return ["request", /ping/i.test(headerOf(item.headers, "content-type")) ? "ping" : "report"];
        if (d === "document" || d === "iframe")
            return ["navigation", d === "iframe" ? "iframe" : "document"];
        if (/^(script|style|image|font|audio|video|track|manifest|worker|sharedworker|serviceworker)$/.test(d))
            return ["resource", d === "style" ? "stylesheet" : d];
        if (item.keepalive && item.method === "POST")
            return ["request", /ping/i.test(headerOf(item.headers, "content-type")) ? "ping" : "beacon"];
        if (item.worker === "service" || item.worker === "shared")
            return ["request", item.worker + "-worker-fetch"];
        return ["request", "fetch"];
    }

    function probeEntries(st, data) {
        const c = st.statics;
        const steps = new Map(st.steps.map(s => [s.i, s]));
        const preflighted = new Set();
        const notes = [];
        const preconnects = new Set();
        for (const s of st.steps) {
            if (s.route)
                c.add({ category: "navigation", kind: "route", method: "GET", url: s.route, state: "would", trigger: triggerOf(s),
                        note: "a client-side route (history." + s.how + "): nothing was loaded; web open loads it as a page" });
            for (const r of s.revealed || [])
                c.add({ category: "navigation", kind: "link", method: "GET", url: r.url, state: "revealed", from: r.from, trigger: triggerOf(s) });
        }
        for (const nav of (data && data.navigations) || []) {
            const s = steps.get(nav.step);
            const kind = navKind(nav, s);
            if (kind === "history" && s && s.route)
                continue; // the probe's own way back
            if (withoutHash(nav.uri) === withoutHash(st.start) && String(nav.uri).includes("#") && kind !== "form-submit")
                continue; // a place in this page
            const e = { category: "navigation", kind, method: nav.method || "GET", url: nav.uri, state: "would", trigger: triggerOf(s) };
            if (nav.frameName)
                e.target = nav.frameName;
            if (s && s.form && kind === "form-submit") {
                e.form = s.form.selector;
                if (s.formData && e.method !== "GET")
                    e.body = { mime: s.form.enctype, text: formBody(s.formData, s.form.enctype) };
            }
            if (kind === "form-submit" && s && s.submitted === "taken over by its script")
                e.note = "its script took the submission over (what it sent instead is listed with the same trigger)";
            e.marks = s ? s.marks : null;
            c.add(e);
        }
        const items = (data && data.items && data.items.items) || [];
        for (const it of items) {
            if (it.preconnect) {
                preconnects.add((parse(it.url) || {}).origin || it.url);
                continue;
            }
            if (it.kind === "preflight") {
                preflighted.add(it.url);
                continue;
            }
            const [category, kind] = itemKind(it);
            const s = steps.get(it.step);
            const e = { category, kind, method: it.method, url: it.url, state: "held", trigger: triggerOf(s) };
            if (it.answered)
                e.note = it.answered;
            if (it.body !== undefined) {
                const text = bodyText(it.body);
                e.body = text !== null ? { mime: headerOf(it.headers, "content-type"), text } : { mime: headerOf(it.headers, "content-type"), base64: it.body };
                if (it.bodySize)
                    e.body.size = it.bodySize;
                if (it.bodyCut)
                    e.body.cut = true;
            } else if (it.bodyFromFiles)
                e.body = { mime: headerOf(it.headers, "content-type"), note: "made of files (not shown)" };
            if (it.type === "message") {
                e.method = null;
                e.body = it.encoding === "base64" ? { base64: it.data, size: it.size } : { text: it.data, size: it.size };
                e.note = "a message sent over a WebSocket already open: not sent";
            }
            const headers = telling(it.headers);
            if (headers)
                e.headers = headers;
            if (it.worker)
                e.worker = it.worker;
            if (it.parentFrame && category !== "navigation")
                e.inFrame = true;
            e.marks = s ? s.marks : null;
            c.add(e);
        }
        const after = new Map();
        for (const e of c.list) {
            if (e.state === "held" && preflighted.has(e.url))
                e.preflight = "answered here, as a server allowing it would (CORS): nothing sent";
            if (e.state === "held" && e.trigger) {
                const key = e.method + " " + e.url;
                if (!after.has(key))
                    after.set(key, new Set());
                after.get(key).add(e.trigger.step);
            }
        }
        for (const e of c.list) {
            const steps = e.state === "held" && after.get(e.method + " " + e.url);
            if (steps && steps.size >= 3)
                e.note = (e.note ? e.note + "; " : "") + "came after " + steps.size + " different actions: likely the page's own (a timer, a batch such as analytics), not this action's";
        }
        if (preconnects.size)
            notes.push("connections the page would have opened ahead (preconnect), not opened: " + [...preconnects].slice(0, 10).join(", "));
        if (data && data.items && data.items.dropped)
            notes.push(data.items.dropped + " more requests were held than are listed");
        for (const d of (data && data.dialogs) || [])
            notes.push("step " + d.step + ": " + d.kind + " \"" + clean(d.message, 120) + "\" (answered: OK)");
        for (const s of st.steps) {
            const what = (s.from.text ? s.from.tag + " \"" + s.from.text + "\"" : s.from.selector);
            if (s.invalid && s.invalid.length)
                notes.push("step " + s.i + " (" + what + "): the form did not go, its fields are not valid: "
                    + s.invalid.slice(0, 5).map(f => f.field + (f.message ? " (" + f.message + ")" : "")).join(", "));
            if (s.needs && s.needs.length)
                notes.push("step " + s.i + " (" + what + "): no value fits " + s.needs.map(n => n.field + (n.pattern ? " (pattern " + n.pattern + ")" : " (" + n.type + ")")).join(", "));
            if (s.error)
                notes.push("step " + s.i + " (" + what + "): " + s.error);
            if (s.route && !s.back)
                notes.push("step " + s.i + " (" + what + "): the page stayed at " + s.route + " (its address put back)");
        }
        return notes;
    }

    // the probe's marks in an entry: which field went where (query, body, path, header)
    function mapMarks(e, allMarks) {
        const marks = Object.assign({}, allMarks || {}, e.marks || {});
        delete e.marks;
        const tokens = Object.keys(marks).filter(t => t);
        if (!tokens.length)
            return;
        const found = [];
        const seenAt = new Set();
        const note = (token, name, where) => {
            const key = token + " " + name + " " + where;
            if (seenAt.has(key))
                return;
            seenAt.add(key);
            const m = marks[token];
            found.push({ name, in: where, field: m.field, source: m.selector, label: m.label, by: m.kind === "option" ? "option" : undefined, token });
        };
        const u = parse(e.url);
        if (u) {
            for (const [k, v] of u.searchParams) {
                for (const t of tokens)
                    if (v.includes(t))
                        note(t, k, "query");
            }
            u.pathname.split("/").forEach((seg, i) => {
                let s = seg;
                try {
                    s = decodeURIComponent(seg);
                } catch (x) { }
                for (const t of tokens)
                    if (s.includes(t))
                        note(t, "path segment " + i, "path");
            });
        }
        const text = e.body && e.body.text;
        if (text) {
            let json = null;
            if (/json/i.test(e.body.mime || "") || /^\s*[[{]/.test(text)) {
                try {
                    json = JSON.parse(text);
                } catch (x) { }
            }
            if (json !== null) {
                const walk = (v, path) => {
                    if (typeof v === "string" || typeof v === "number") {
                        for (const t of tokens)
                            if (String(v).includes(t))
                                note(t, path || "(the body)", "body");
                    } else if (v && typeof v === "object") {
                        for (const k of Object.keys(v).slice(0, 500))
                            walk(v[k], Array.isArray(v) ? path + "[" + k + "]" : path ? path + "." + k : k);
                    }
                };
                walk(json, "");
            } else if (!/multipart/i.test(e.body.mime || "") && (/x-www-form-urlencoded/i.test(e.body.mime || "") || /^[\w.%+-]+=[^&;]*(&[\w.%+-]+=[^&;]*)*$/.test(text))) {
                for (const [k, v] of new URLSearchParams(text)) {
                    for (const t of tokens)
                        if (v.includes(t))
                            note(t, k, "body");
                }
            } else {
                const re = /name="([^"]+)"[^\n]*\r?\n(?:[^\n]*\r?\n)*?\r?\n([^\r\n]*)/g;
                let any = false;
                for (let m; (m = re.exec(text));) {
                    for (const t of tokens)
                        if (m[2].includes(t))
                            note(t, m[1], "body"), any = true;
                }
                if (!any) {
                    for (const [k, v] of text.split(/; |\r\n/).map(p => p.split("="))) {
                        for (const t of tokens)
                            if (v && v.includes(t))
                                note(t, k, "body"), any = true;
                    }
                }
                if (!any)
                    for (const t of tokens)
                        if (text.includes(t))
                            note(t, "(in the body)", "body");
            }
        }
        for (const k in e.headers || {}) {
            for (const t of tokens)
                if (String(e.headers[k]).includes(t))
                    note(t, k, "header");
        }
        if (!found.length)
            return;
        e.mapped = found.map(f => {
            const o = Object.assign({}, f);
            delete o.token;
            return o;
        });
        const holder = name => "{" + name + "}";
        let template = e.url;
        let body = e.body && e.body.text;
        const escapeRe = text => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        for (const f of found) {
            const name = holder(f.field);
            if (marks[f.token].kind === "option") {
                // an option's value is a word that may be anywhere: only where it was found, whole
                const pair = new RegExp("(^|[?&;]|\\r\\n)(" + escapeRe(encodeURIComponent(f.name)) + "|" + escapeRe(enc(f.name)) + ")=" + escapeRe(enc(f.token)) + "(?=$|[&#;]|\\r\\n)", "g");
                if (f.in === "query")
                    template = template.replace(pair, (all, lead, key) => lead + key + "=" + name);
                else if (body) {
                    body = body.replace(pair, (all, lead, key) => lead + key + "=" + name);
                    body = body.split(JSON.stringify(f.token)).join(JSON.stringify(name));
                }
                continue;
            }
            const value = marks[f.token].value || f.token;
            // the whole value put in the field, as it is and as a URL or a form body has it
            for (const form of [value, encodeURIComponent(value), enc(value), f.token]) {
                template = template.split(form).join(name);
                if (body)
                    body = body.split(form).join(name);
            }
        }
        if (template !== e.url)
            e.template = template;
        if (body && body !== e.body.text)
            e.body.template = body;
    }

    // ── patterns: addresses that differ in a number, an id, a value ─────────────────────────

    function patternOf(url) {
        const u = parse(url);
        if (!u || !/^https?:$/.test(u.protocol))
            return null;
        const segments = u.pathname.split("/").map(s =>
            /^\d+$/.test(s) ? "{n}"
            : /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(s) ? "{uuid}"
            : /^[0-9a-f]{12,}$/i.test(s) && /\d/.test(s) && /[a-f]/i.test(s) ? "{hex}"
            : /^\d{4}-\d{2}-\d{2}$/.test(s) ? "{date}"
            : /^[a-z][\w-]*[-_]\d+$/i.test(s) ? s.replace(/\d+$/, "{n}") : s);
        const keys = [...new Set([...u.searchParams.keys()])].sort();
        return u.origin + segments.join("/") + (keys.length ? "?" + keys.map(k => k + "=").join("&") : "");
    }

    function patterns(list) {
        const groups = new Map();
        for (const e of list) {
            if (e.category !== "navigation" || e.method !== "GET" || e.template)
                continue;
            const p = patternOf(e.url);
            if (!p)
                continue;
            if (!groups.has(p))
                groups.set(p, []);
            groups.get(p).push(e);
        }
        const out = [];
        for (const [pattern, entries] of groups) {
            if (entries.length < 2)
                continue;
            const varying = pattern.includes("{") || entries.some(e => (parse(e.url) || {}).search !== (parse(entries[0].url) || {}).search);
            if (!varying)
                continue;
            out.push({ pattern, count: entries.length, entries: entries.map(e => e.n), examples: entries.slice(0, 5).map(e => e.url) });
        }
        return out.sort((a, b) => b.count - a.count).slice(0, 50);
    }

    // ── the map, as text, JSON or XML ────────────────────────────────────────────────────────

    function selected(o, e) {
        if (o.categories && !o.categories.includes(e.category) && !(o.kinds && o.kinds.includes(e.kind)))
            return false;
        if (o.kinds && !o.categories && !o.kinds.includes(e.kind))
            return false;
        if (o.methods && !o.methods.includes(String(e.method || "-").toUpperCase()))
            return false;
        if (o.sameOrigin && !sameOrigin(e.url))
            return false;
        if (!o.resources && e.category === "resource" && !(o.categories && o.categories.includes("resource")))
            return false;
        if (o.text && !(e.url + " " + JSON.stringify(e.from || {}) + " " + JSON.stringify(e.trigger || {})).toLowerCase().includes(o.text.toLowerCase()))
            return false;
        return true;
    }

    function size(n) {
        return n >= 1048576 ? (n / 1048576).toFixed(1) + " MB" : n >= 1024 ? (n / 1024).toFixed(1) + " KB" : n + " B";
    }

    function whoText(f) {
        if (!f)
            return "";
        if (f.action === "background")
            return "the page by itself";
        const what = f.text ? f.tag + " \"" + f.text + "\"" : f.selector;
        const verb = { click: "click", submit: "submit", type: "type into", change: "change" }[f.action];
        return (verb ? verb + " " : "") + what + (f.text && f.selector && verb ? " (" + f.selector + ")" : "") + (f.frame ? " in " + f.frame : "")
            + (f.hidden ? " (hidden)" : "");
    }

    function paramLine(p) {
        const bits = [p.type || "text"];
        if (p.required)
            bits.push("required");
        if (p.optional)
            bits.push("optional");
        if (p.fixed)
            bits.push("= " + JSON.stringify(p.value || ""));
        else if (p.value !== undefined && p.value !== "" && p.type !== "checkbox")
            bits.push("now " + JSON.stringify(p.value));
        if (p.type === "checkbox")
            bits.push("sends " + JSON.stringify(p.value || "on") + " when checked" + (p.checked ? " (checked)" : ""));
        if (p.options)
            bits.push(p.options.slice(0, 12).map(o => o.value === "" ? "\"\"" : o.value).join(" | ") + (p.options.length > 12 || p.moreOptions ? " | …" : ""));
        for (const k of ["minlength", "maxlength", "min", "max", "step", "pattern", "accept"])
            if (p[k] !== undefined)
                bits.push(k + " " + p[k]);
        if (p.placeholder)
            bits.push("placeholder " + JSON.stringify(p.placeholder));
        if (p.label)
            bits.push(JSON.stringify(p.label));
        if (p.suggestions)
            bits.push("suggests " + p.suggestions.slice(0, 5).join(", "));
        return p.name + "  " + bits.join(", ") + (p.source ? "   ← " + p.source : "");
    }

    function preview(text, max) {
        text = String(text);
        return text.length > max ? text.slice(0, max) + "… (" + text.length + " characters)" : text;
    }

    function asText(map) {
        const lines = [];
        const counts = CATEGORIES.map(c => c + ": " + (map.counts[c] || 0)).join("   ");
        lines.push("map of " + map.url + (map.title ? "  \"" + map.title + "\"" : ""));
        lines.push(map.mode === "probe" ? "probe: " + map.probe.summary : "static: read from the page as it is (nothing clicked, nothing sent; web map --probe tries what is on it)");
        lines.push(counts + (map.shown < map.total ? "   (" + map.shown + " of " + map.total + " shown: filters)" : ""));
        for (const category of CATEGORIES) {
            const list = map.entries.filter(e => e.category === category);
            if (!list.length)
                continue;
            lines.push("");
            lines.push(category + " (" + list.length + ")");
            for (const e of list) {
                const method = (e.method || "-").padEnd(5) + " ";
                const kind = e.kind.padEnd(17) + " ";
                const st = e.state.padEnd(8) + " ";
                let tail = "";
                if (e.trigger)
                    tail = "   ← " + whoText(e.trigger);
                else if (e.from)
                    tail = "   " + whoText(e.from);
                const facts = [];
                if (e.status)
                    facts.push(String(e.status));
                if (e.size)
                    facts.push(size(e.size));
                if (e.failed)
                    facts.push("failed: " + e.failed);
                if (e.count > 1)
                    facts.push("×" + e.count);
                if (e.target)
                    facts.push("target " + e.target);
                if (e.download)
                    facts.push("download");
                if (e.delay !== undefined)
                    facts.push("after " + e.delay + " s");
                if (e.action)
                    facts.push("does something: " + e.action);
                lines.push(String(e.n).padStart(4) + "  " + method + kind + st + (e.template || e.url) + (facts.length ? "  [" + facts.join(", ") + "]" : "") + tail);
                if (e.template && e.mapped)
                    lines.push("        as the probe filled it: " + e.url);
                for (const p of e.params || [])
                    lines.push("        " + paramLine(p));
                if (e.body) {
                    const b = e.body;
                    const content = b.template || b.text;
                    lines.push("        body" + (b.mime ? " " + b.mime : "") + (b.size ? " (" + size(b.size) + (b.cut ? ", cut" : "") + ")" : "") + ": "
                        + (content !== undefined ? preview(content, 600) : b.base64 !== undefined ? "(binary, " + size(Math.floor(b.base64.length * 3 / 4)) + ")" : b.note || ""));
                }
                for (const m of e.mapped || [])
                    lines.push("        " + m.in + " " + m.name + " ← " + (m.label ? "\"" + m.label + "\" " : "") + (m.source || m.field) + (m.by ? " (its option)" : ""));
                if (e.headers)
                    lines.push("        headers: " + Object.keys(e.headers).map(k => k + ": " + preview(e.headers[k], 80)).join("; "));
                if (e.preflight)
                    lines.push("        CORS preflight: " + e.preflight);
                if (e.note)
                    lines.push("        " + e.note);
            }
        }
        if (map.patterns.length) {
            lines.push("");
            lines.push("patterns (addresses alike but for a number or a value)");
            for (const p of map.patterns)
                lines.push("  " + p.pattern + "   " + p.count + ": #" + p.entries.slice(0, 12).join(" #") + (p.entries.length > 12 ? " …" : ""));
        }
        if (map.skipped.length) {
            const risky = map.skipped.filter(s => s.why === "risky"), similar = map.skipped.filter(s => s.why === "similar");
            lines.push("");
            if (risky.length)
                lines.push("not tried (" + risky.length + "): " + risky.slice(0, 8).map(s => whoText(s.from)).join("; ") + " — could end the session in this browser (--risky tries them)");
            if (similar.length)
                lines.push("not tried (" + similar.length + "): like ones tried (--similar N tries more of each kind)");
        }
        if (map.notes.length) {
            lines.push("");
            for (const n of map.notes)
                lines.push("note: " + n);
        }
        return lines.join("\n") + "\n";
    }

    function xmlText(text) {
        return String(text).replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f￾￿]/g, "�")
            .replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    }

    function xmlAttr(name, value) {
        if (value === undefined || value === null || value === false || value === "")
            return "";
        return " " + name + "=\"" + xmlText(value === true ? "true" : value).replace(/"/g, "&quot;").replace(/\n/g, "&#10;").replace(/\r/g, "&#13;").replace(/\t/g, "&#9;") + "\"";
    }

    function xmlFrom(tag, f) {
        if (!f)
            return "";
        return "    <" + tag + xmlAttr("step", f.step) + xmlAttr("action", f.action) + xmlAttr("tag", f.tag) + xmlAttr("selector", f.selector)
            + xmlAttr("text", f.text) + xmlAttr("frame", f.frame) + xmlAttr("hidden", f.hidden) + xmlAttr("shadow", f.shadow) + "/>\n";
    }

    function asXml(map) {
        const out = ['<?xml version="1.0" encoding="UTF-8"?>\n'];
        out.push("<map" + xmlAttr("version", "1") + xmlAttr("mode", map.mode) + xmlAttr("url", map.url) + xmlAttr("title", map.title)
            + xmlAttr("total", map.total) + xmlAttr("shown", map.shown) + xmlAttr("sent", "0") + ">\n");
        if (map.probe)
            out.push("  <probe" + Object.keys(map.probe).map(k => xmlAttr(k, map.probe[k])).join("") + "/>\n");
        for (const e of map.entries) {
            out.push("  <entry" + xmlAttr("n", e.n) + xmlAttr("category", e.category) + xmlAttr("kind", e.kind) + xmlAttr("method", e.method)
                + xmlAttr("state", e.state) + xmlAttr("status", e.status) + xmlAttr("size", e.size) + xmlAttr("count", e.count > 1 ? e.count : "")
                + xmlAttr("target", e.target) + xmlAttr("action", e.action) + xmlAttr("origin", sameOrigin(e.url) ? "same" : "cross") + ">\n");
            out.push("    <url>" + xmlText(e.url) + "</url>\n");
            if (e.template)
                out.push("    <template>" + xmlText(e.template) + "</template>\n");
            out.push(xmlFrom("from", e.from));
            out.push(xmlFrom("trigger", e.trigger));
            for (const a of e.alsoFrom || [])
                out.push(xmlFrom("also", a));
            for (const p of e.params || []) {
                out.push("    <param" + ["name", "in", "type", "required", "optional", "fixed", "value", "checked", "label", "placeholder", "pattern", "min", "max",
                    "step", "minlength", "maxlength", "accept", "source"].map(k => xmlAttr(k, p[k])).join(""));
                if (p.options) {
                    out.push(">\n");
                    for (const o of p.options)
                        out.push("      <option value=\"" + xmlText(o.value).replace(/"/g, "&quot;") + "\"" + xmlAttr("text", o.text) + "/>\n");
                    out.push("    </param>\n");
                } else
                    out.push("/>\n");
            }
            for (const m of e.mapped || [])
                out.push("    <mapped" + xmlAttr("name", m.name) + xmlAttr("in", m.in) + xmlAttr("field", m.field) + xmlAttr("source", m.source) + xmlAttr("label", m.label) + "/>\n");
            if (e.body) {
                const b = e.body;
                out.push("    <body" + xmlAttr("mime", b.mime) + xmlAttr("size", b.size) + xmlAttr("cut", b.cut) + xmlAttr("encoding", b.base64 !== undefined ? "base64" : "")
                    + ">" + xmlText(b.text !== undefined ? b.text : b.base64 !== undefined ? b.base64 : b.note || "") + "</body>\n");
                if (b.template)
                    out.push("    <bodyTemplate>" + xmlText(b.template) + "</bodyTemplate>\n");
            }
            for (const k in e.headers || {})
                out.push("    <header" + xmlAttr("name", k) + ">" + xmlText(e.headers[k]) + "</header>\n");
            if (e.preflight)
                out.push("    <preflight>" + xmlText(e.preflight) + "</preflight>\n");
            if (e.note)
                out.push("    <note>" + xmlText(e.note) + "</note>\n");
            out.push("  </entry>\n");
        }
        for (const p of map.patterns) {
            out.push("  <pattern" + xmlAttr("pattern", p.pattern) + xmlAttr("count", p.count) + xmlAttr("entries", p.entries.join(" ")) + ">\n");
            for (const x of p.examples)
                out.push("    <example>" + xmlText(x) + "</example>\n");
            out.push("  </pattern>\n");
        }
        for (const s of map.skipped)
            out.push("  <skipped" + xmlAttr("why", s.why) + ">\n" + xmlFrom("from", s.from) + "  </skipped>\n");
        for (const n of map.notes)
            out.push("  <note>" + xmlText(n) + "</note>\n");
        out.push("</map>\n");
        return out.join("");
    }

    function render(o, c, extra) {
        const list = c.list.slice();
        const order = { navigation: 0, request: 1, resource: 2, other: 3 };
        // in the order of the categories; within one, in the order found
        list.forEach((e, i) => { e._i = i; });
        list.sort((a, b) => order[a.category] - order[b.category] || a._i - b._i);
        const total = list.length;
        const shown = list.filter(e => selected(o, e));
        shown.forEach((e, i) => {
            e.n = i + 1;
            delete e._i;
        });
        const counts = {};
        for (const e of shown)
            counts[e.category] = (counts[e.category] || 0) + 1;
        const map = Object.assign({ map: 1, url: location.href, title: document.title, mode: "static", sent: 0, total, shown: shown.length, counts,
                                    entries: shown, patterns: patterns(shown), skipped: [], notes: [] }, extra);
        if (state && state.start && map.mode === "probe") {
            map.url = state.start;
            map.title = state.title;
        }
        for (const e of shown)
            delete e._i;
        const text = o.format === "json" ? JSON.stringify(map, null, 1) + "\n" : o.format === "xml" ? asXml(map) : asText(map);
        const summary = map.mode === "probe" ? map.probe.summary : "read from the page as it is";
        return shown.length + "\t" + (o.format || "text") + "\t" + summary.replace(/[\t\n]/g, " ") + "\n" + text;
    }

    function staticMap(o, data) {
        state = null;
        const c = collect(data && data.records);
        const notes = [];
        if (!data || !data.records || !data.records.length)
            notes.push("what the page loaded: its Performance timeline (addresses, no methods); web devtools on before a load records the methods, statuses and bodies");
        if (document.readyState !== "complete")
            notes.push("the page was still loading (web wait load, then web map again)");
        for (const e of c.list) {
            if (e.marks)
                delete e.marks;
        }
        return render(o, c, { notes });
    }

    function finish(o, data) {
        const st = state;
        if (!st)
            return "0\t" + (o.format || "text") + "\tno probe\nno probe\n";
        try {
            if (st.observer)
                st.observer.disconnect();
        } catch (e) { }
        const putBack = [];
        if (storageBack(localStorage, st.storage.local))
            putBack.push("localStorage");
        if (storageBack(sessionStorage, st.storage.session))
            putBack.push("sessionStorage");
        try {
            scrollTo(st.scroll[0], st.scroll[1]);
        } catch (e) { }
        const notes = probeEntries(st, data);
        const allMarks = {};
        for (const s of st.steps)
            Object.assign(allMarks, s.marks);
        for (const e of st.statics.list) {
            if (e.state !== "declared" || e.marks)
                mapMarks(e, e.marks ? null : allMarks);
            delete e.marks;
        }
        if (putBack.length)
            notes.push("what the page's scripts changed in this browser's " + putBack.join(" and ") + " was put back");
        const d = data || {};
        const held = (d.items && d.items.items || []).filter(i => !i.preconnect && i.kind !== "preflight").length;
        const navs = ((d.navigations) || []).length;
        const tried = st.steps.length;
        const probe = {
            tried, candidates: st.list.length, seconds: +(((d.elapsedMs || 0) / 1000).toFixed(1)), held, navigations: navs,
            stopped: d.stopped || "", page: d.keepPage ? "kept" : "discarded",
        };
        probe.summary = tried + " of " + st.list.length + " things tried (clicked, typed into, submitted) in " + probe.seconds + " s"
            + (d.stopped ? " (" + d.stopped + ")" : "") + "; nothing sent: " + held + " request" + (held === 1 ? "" : "s") + " held and dropped, "
            + navs + " navigation" + (navs === 1 ? "" : "s") + " stopped; the page " + (d.keepPage
                ? "was kept (what its scripts kept back may go out later)"
                : "was discarded after (nothing its scripts kept back can go out later; web reload loads it again)");
        return render(o, st.statics, { mode: "probe", probe, skipped: st.skipped, notes });
    }

    return { static: staticMap, prepare, click, after, finish };
})
