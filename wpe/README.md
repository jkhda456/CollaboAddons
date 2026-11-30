# wpe add-on

A web browser for agents in the sandbox: **WPE WebKit 2.54.1** built for the guest (WebAssembly
Linux), shown on the guest's display (`gui`, [tools/gui](../../tools/gui)) and driven from the
command line by `web`. Pages run as in a desktop browser — HTML, CSS, JavaScript, web fonts,
cookies and storage, forms, redirects, HTTPS — and an agent reads them as text with every link,
button and field numbered, acts on them with real pointer and key events, and looks at them as
screenshots.

```
$ web open news.ycombinator.com
https://news.ycombinator.com/
Hacker News

$ web read | head
Hacker News
https://news.ycombinator.com/

 [1](link) <https://news.ycombinator.com/> [2]Hacker News <https://news.ycombinator.com/news> [3]new ...
...
$ web click 'new'                    # by text, [N] number or CSS selector; waits for the new page
$ web type 'webkit' 'input[name=q]'; web key Enter
$ web screenshot                     # /tmp/web.png (gui screenshot web)
$ web click 640 220 --screenshot /tmp/click.png   # and a picture of where it clicked: ring, frame, caption
$ web search 'wpe webkit'            # DuckDuckGo, else Bing, Google, Brave: past an engine's robot check
$ web open https://site.example/     # "challenge: cloudflare: ..." on a last line: a robot check
$ web challenge solve                # waited for, its box clicked as a person does: "passed (cloudflare)"
$ web identity                       # Safari on a Mac, a real machine's screen; web tz auto: the address's zone
$ web header set Referer https://example.com/ --host example.com
$ web run extract.js 'h2'            # a JavaScript file in the page: return, await, args
$ web history 5                      # the last pages visited

$ web devtools on                    # developer tools: record the network from here on
$ web open example.com; web network  # every request: status, method, type, size, time, address
$ web network show api/items         # one in detail: headers as sent, body, timing, response
$ web network search sessionToken    # in every request's address, headers, bodies, messages
$ web har site.har                   # all of it as an HTTP Archive; web har view FILE reads one
$ web network export api/items       # one request as a curl command (cookies and all), to run again
$ web network export 12 --as python -o replay.py   # or fetch, node, http (.http), raw, har: into a file

$ web intercept on --type document,fetch   # those requests now pause before they go
$ web open example.com               # exit 6: it ends as the document's request pauses, listed
$ web intercept show 1               # what would go: method, address, headers, body
$ web intercept send 1 --header 'X-Debug: 1'   # let it go (changed); or drop 1, respond 1 --body ...
$ web wait load                      # until the page has loaded, or the next request pauses (6)
$ web intercept on api --stage body,messages   # responses with their bodies; WebSocket messages
$ web intercept body 7               # a response's own body, before the page gets it
$ web --capabilities                 # what can be intercepted, as JSON (for programs)

$ web map                            # where the page can go, nothing sent: links, forms with their parameters, patterns
$ web map --probe --json -o map.json # and what each button would do: POST, fetch, WebSocket, routes — held, never sent

$ web proxy http://127.0.0.1:8080    # this browser's requests through a proxy (socks5://..., USER:PASSWORD@)
$ web proxy ca burp-ca.der           # and trust a TLS-reading proxy's certificate authority
```

| In the guest | |
|---|---|
| `/usr/bin/web` | the command agents use (C, 130 KB; `web help`, `web --agent-help`) |
| `/usr/bin/wpe-browser` | the browser: WebKit's UI, web and network processes in one static program |
| `/usr/libexec/wpe-webkit-2.0/WPEWebProcess`, `WPENetworkProcess` | links to it, where WebKit starts its processes |
| `/etc/fonts`, `/usr/share/fonts` | fontconfig, DejaVu (Latin, Greek, Cyrillic), Nanum Gothic (Korean, Hanja, kana) |
| `/usr/share/mime/globs2` | file types by name for `file://` pages and downloads (`share/mime`, the web's common types) |

## Turning it on

```json
"addons": {"wpe": {}}
```

or `--addon-dir addons/wpe/out --addon wpe` on the engine's command line. It needs the tools image
(the display; on by default) to show pages and take screenshots; without it the browser still
starts (headless) and `web read`, `web eval` and the actions work, `--screenshot` too. The sandbox's network policy
applies to the browser as to everything in the guest.

From the host, the Dart package wraps `web` as LLM tools: `WebTools` (`web_open`, `web_read`,
`web_act`, `web_eval` (a script or a file), `web_screenshot`, `web_info`, `web_history`,
`web_configure` (user agent, headers, languages, cookies)), next to `SandboxTools` and `GuiTools`;
`WebTools(sandbox, userAgent: 'chrome', headers: {...}, languages: ['ko-KR'])` is what its browser
starts with.

## Commands

`web [-n NAME] [OPTION...] COMMAND`: each command talks to the browser named NAME (`web` by
default), and starts it first if it is not running. Several names are several browsers, each with
its own cookies, storage and history (`~/.local/share/collabo-web/NAME`).

`web --agent-help [TOPIC...|all]` (also `web agent-help`) prints a guide written for an LLM agent
([browser/agent-help.txt](browser/agent-help.txt), built into `web` by `gen-js.py`). Alone it
prints the short guide (about 4 KB, ~1k tokens, the part before the first `## ` topic, kept under
6 KB by the tests): a real session, the rules that matter most (`[N]` exists only after a `read`,
`type` adds to a field, a 404 page loads with exit 0...), one line of commands per topic, the exit
statuses. An agent reads that first and then only the topic it needs: `web --agent-help topics`
lists them — start, read, act, wait, screenshot, js, identity, challenge, network, intercept, map,
browsers, proxy, errors, recipes — and a topic's first letters print just it
(`web --agent-help net inter`): each leads with real output, then its options and pitfalls.
`web --agent-help all` prints everything (about 45 KB). It needs no browser.

| Command | |
|---|---|
| `open URL [TIMEOUT]` | load a page and wait for it (seconds, 60); a bare host gets `https://`, words become a search; a robot check on the page is named on a last line (`challenge: cloudflare: ...`) |
| `back`, `forward`, `reload` | history, waiting for the page |
| `info` | address, title, loading, history, size, user agent, the last error or dialog |
| `history [N \| --all] [TEXT]`, `history clear` | the pages visited, oldest first, the last N (30): time, title, address; TEXT: those whose address or title has it. Every committed load (links, forms, `back`, `reload`) and every move within a page (a single-page application's `pushState`); kept in the browser's data folder (`history.tsv`, the last 5000) across restarts, in memory only with `--ephemeral` |
| `wait [load \| text STR \| selector CSS \| gone CSS] [TIMEOUT]` | until the page is so |
| `read [MAX] [--all]` | the page as text in reading order: headings `#`, lists `-`, links with their address, fields with their value; every visible link, button and field numbered `[N]` |
| `text`, `html [CSS]`, `links` | the page's text, HTML, links |
| `eval [--isolated] JS` | JavaScript in the page; the result as JSON. `--isolated`: in a JavaScript world of its own, the page's DOM without its variables, where the page can neither see it nor change what it calls (the browser's own scripts always run so) |
| `run [--timeout S] [--isolated] FILE\|- [ARG...]` | a JavaScript file (`-`: stdin) in the page, as the body of an async function: `return` gives the result (JSON), `await` waits (up to S seconds, 120), `args` holds the ARGs as strings; an error names the file's line. `web` reads the file, so a path is the caller's |
| `search WORDS... [--engine E[,E...]]` | a web search: the results page of the first engine that lets the browser in — DuckDuckGo, else Bing, Google, Brave (or those given, in order; `naver` too) — moving on from one that shows a robot check or refuses; the answer names the engine and those it passed over |
| `challenge [status]`, `challenge solve [TIMEOUT]` | the robot check on the page (below): what it is and what gets past it; `solve` gets past it as a person does (seconds, 90): exit 0 passed (the page's address and title), 3 still there, 1 a picture puzzle or a refusal |
| `screenshot [FILE] [--max-width N]` | PNG of the page (`gui screenshot`) |
| `click TARGET \| X Y` (`dblclick`, `rightclick`) | a TARGET is an `[N]` from `read`, a CSS selector, or a link's or button's text; scrolled into view, clicked where it is on top; a click that loads a page waits for it |
| `type TEXT [TARGET]` | types into TARGET (clicked first) or what has the focus: key events per character (any language) |
| `key KEY...` | `Enter`, `Tab`, `Escape`, `ArrowDown`, `Backspace`, `ctrl+a`, `shift+Tab`, … |
| `select TARGET VALUE`, `hover TARGET`, `scroll [down\|up\|left\|right [N] \| top \| bottom]` | |
| `... --screenshot FILE` | with any of the actions above, `open`, `back`, `forward`, `reload` or `wait`: also a PNG of the page into FILE with where the action went marked (below) |
| `list`, `resize WxH`, `close` | the browsers; the page's size; end one |

`--screenshot FILE` (or `--screenshot=FILE`, anywhere after the command) is for checking that an
action went where it was meant to: the answer ends with `screenshot: FILE (1024x768, before the
click; marked: the point and the element)`, and the picture shows the view with a red ring (with
ticks; a dot for a press, two rings for `dblclick`) at the point the pointer went, a frame around
the element it acted on — the target found, or for `click X Y` what is at that point — and a
caption in a corner clear of them (`click (512, 300) · button "Search"`, `type 9 characters ·
input "your name"`, `scroll down 3 · y 0 → 249`). A click (`dblclick`, `rightclick`) is pictured
as it goes in, after the target was scrolled into view, so a click that loads another page still
shows what was clicked (`web screenshot` shows the new one); `hover`, `type`, `select` and `key`
(the focused element framed) once done and drawn, `scroll` once the page has stopped moving (an
arrow the way it went, the answer saying from where to where), `open`, `back`, `forward`,
`reload` once loaded, `wait` as it ends. The picture is WebKit's snapshot of the view, so it works
without the display too; the display's `capture: false` setting (gui status) refuses it as it
refuses `gui screenshot`. A picture that cannot be taken never fails the action: its answer and exit
status are the action's, with `screenshot not taken: WHY` at the end. It adds about 50 ms (a
scroll: until the page settles, ½ s or so). `web` writes FILE's path as the caller means it; its
folder must exist.

How the browser presents itself, for sites that turn it away or want a condition met. Each applies
from the next request on (`web reload` shows the current page with it); `web settings` shows them
all.

| Command | |
|---|---|
| `ua [PROFILE \| 'USER AGENT' \| list]` | the User-Agent: a profile — `safari` (the default, also `default`: Safari 26 on a Mac, the same engine, the closest match), `webkit` (WebKit's own on desktop Linux), `chrome`, `edge`, `firefox` (on Windows), `iphone`, `android` (mobile sites; with `web resize 390x844`) — or any string. What the page sees follows it, answered by WebKit (patch 0012, in workers too): `navigator.platform` (WebKit's own says `Linux wasm32`), `vendor`, `hardwareConcurrency`, `maxTouchPoints`, the screen and window of a machine of that kind; Firefox's `oscpu` and Chromium's `userAgentData` by a script (`identity.js`); a Chromium user agent also sends Chrome's client hints (`Sec-CH-UA`, `-Mobile`, `-Platform`) to https sites |
| `identity [new [SEED]]` | who the browser says it is, all of it: the user agent, the machine (screen and its available area, the window's place and the browser's bars around the page, cores, touch points), languages, time zone, human input. The machine is one of real ones of the user agent's kind (Camoufox's recorded device presets, at a scale of 1), drawn by a seed kept in the browser's data folder (`identity-seed`): the same browser stays the same machine across restarts. `new`: another one (SEED: that one) |
| `tz [ZONE \| auto \| default]` | the time zone pages see (`Date`, `Intl`, in workers too): an IANA name (`Asia/Seoul`); `auto`: where the browser's address is (asked of ipinfo.io, else ipapi.co, once); `default`: the guest's, UTC |
| `humanize [on \| off]` | input as a person gives it (on, the default): the pointer travels to what it acts on along a person's path (and to a point near the element's middle, not its exact center), buttons and keys are held and spaced as a person's, the wheel turns notch by notch; off: each action's events at once, as before |
| `header [list]`, `header set NAME VALUE [--host HOST]`, `header unset NAME [--host HOST]`, `header clear` | headers put on every request pages make — the document, its images, scripts and styles, `fetch` and `XMLHttpRequest` — or, with `--host`, on those to HOST and its subdomains (do so for credentials); `set 'NAME: VALUE'` works too; an empty VALUE takes the header off the requests (curl's `-H 'NAME:'`). They replace the browser's own (`User-Agent`, `Referer`, `Accept-Language`...). Not `Cookie` (the cookie jar replaces it: `web cookie`) nor what the network stack sets (`Host`, `Content-Length`) |
| `lang [LANGUAGES \| default]` | preferred languages, `ko-KR,en` or an Accept-Language: the `Accept-Language` header, `navigator.languages`, the default locale of `Intl`. With Safari's identity, as Safari tells them: the first one to pages (`["ko-KR"]`) and with its base to servers (`ko-KR,ko;q=0.9`) |
| `cookie [list [URL] [--all]]`, `cookie set COOKIE... [--url URL]`, `cookie delete NAME [--url URL \| --all]`, `cookie clear` | the cookie jar. A COOKIE is a Set-Cookie (`sid=1; Domain=example.com; Path=/; Max-Age=3600; Secure; HttpOnly`) or a Cookie header (`a=1; b=2`: two cookies); it is for the page's site unless `--url` or `Domain=` says, for its whole site unless `Path=` says. A list prints them as Set-Cookies |
| `inject [list]`, `inject add FILE\|-`, `inject remove FILE`, `inject clear` | JavaScript run at the start of every page, in every frame, before the page's own scripts (Playwright's `addInitScript`): polyfills, stubs, hooks |
| `settings` | the user agent, languages, headers, injected scripts, developer tools and proxy |

The developer tools: the network as a browser's developer tools (WebKit's Web Inspector, Chrome's
DevTools) record it, for seeing what a page asks for and gets, and saving it as an HTTP Archive
(HAR 1.2). Off until turned on (`web devtools on`, the option `--devtools`, `WEB_DEVTOOLS=1`);
while on, every request the page makes is kept — the document, its subresources, `fetch` and
`XMLHttpRequest`, its frames' and dedicated workers' requests, WebSockets — across navigations,
also to other sites (another page process) and after a crash of the page's process.

| Command | |
|---|---|
| `devtools [status]`, `devtools on [--bodies text\|all\|none]`, `devtools off`, `devtools toggle` | the recording. `--bodies`: the response bodies kept as they come — `text` (the default: documents, scripts, styles, JSON, XML, SVG, form data), `all` (images and fonts too, as base64), `none`; at most 8 MB each and 64 MB in all (the oldest go first). Off keeps what was recorded |
| `network [TEXT] [--type T] [--status S] [--failed] [--last N \| --all]` | the requests recorded, oldest first, the last 100: number, status (`...` loading, `failed`), method, type (`document`, `stylesheet`, `script`, `image`, `font`, `xhr`, `fetch`, `websocket`, `other`...), bytes transferred (`(memory)`, `(disk)`: from a cache), time, address, where a redirect went; TEXT: those whose address has it; `--type xhr` takes fetch too, `--status 4xx`, `--failed` (an error or 4xx/5xx) |
| `network show N\|TEXT` | one (by its number, or the last whose address has TEXT): status, HTTP version, the server's address and port, connection, priority, TLS version and cipher, the timings (blocked, DNS, connect, TLS, send, wait, receive), the initiator (the parser's line, the script's frame), sizes (headers, body, decoded), the request's headers as they went over the wire (with the cookies the network process added), its query and body, the response's headers and the start of its body; a WebSocket's messages |
| `network body N\|TEXT [FILE]` | the response body (text to stdout, a binary one into FILE); one not kept is read from the page's process if it still has it |
| `network search TEXT [--case] [--regex] [--in url,headers,body,messages] [--url T] [--type T] [--status S] [--failed] [--max N]` | TEXT (any case, unless `--case`; a JavaScript regular expression with `--regex`) in every request's address, request and response headers, request body, response body (kept ones; base64 text decoded) and WebSocket messages, as the Network panel's search: by request, each match with where it is (`response body LINE:COLUMN`) and the text around it (a long line cut to it), 5 per request, `--max` (200) in all; `--in` where to look, the other options which requests. Waits for the bodies still being read; says how many text bodies were not kept. Exit 4: no match |
| `network watch [TEXT...] [--timeout S]` | each request as it finishes, from now on (turns the tools on), until S seconds or interrupted; the listing's options filter it |
| `network clear` | forget what was recorded |
| `har [FILE] [--no-bodies]` | the recording as a HAR file (default `/tmp/NAME.har`): pages (title, `onContentLoad`, `onLoad`), entries as the Web Inspector exports them (timings, sizes, `serverIPAddress`, `connection`, cookies, `postData`, `queryString`, `content.text`) and Chrome's fields (`_resourceType`, `_initiator`, `_priority`, `_transferSize`, `_fromCache`, `_webSocketMessages`, `_error`); still loading: `_pending` |
| `har view FILE [N \| TEXT... \| --type T ...]` | a HAR file, this browser's or another's (Chrome, Firefox, Safari): its requests listed as `network` lists them, or entry N in detail |
| `har search FILE TEXT [OPTION...]` | a HAR file searched as `network search` searches the recording |
| `network export N... [--as FORMAT] [-o FILE] [--no-cookies] [--type T] [--status S] [--failed]` | requests one by one, as commands and files of other tools: printed, or into FILE (a script starts with its `#!` line and is made executable). Each as it went over the wire — the headers the network process sent, the cookies among them (`--no-cookies` leaves them out), its body — less what the tool sets itself (`Host`, `Content-Length`, `Connection`; `Accept-Encoding` becomes curl's `--compressed`). FORMAT: `curl` (the default, as a browser's *Copy as cURL*: POSIX shell quoting, `--data-raw`, `--globoff` for an address with `[]{}`), `fetch` (as *Copy as fetch*, for a page's console or `web run`: what a script may set, the cookies as `credentials`), `node` (Node.js's `fetch`, every header, printing the response), `python` (the standard library's `urllib`, no pip; prints the response, a 4xx/5xx too), `http` (a `.http` file of VS Code's REST Client and JetBrains' HTTP Client), `raw` (the HTTP/1.1 message itself, CRLF: Burp's Repeater, `nc`), `har` (a HAR of just those, with their pages and bodies: Postman, Insomnia, a browser's import). N: a number, `N-M`, `all`, or a part of the address (the last request that has it); several can be given; the options narrow them. A WebSocket goes in `raw`, `http` and `har` only (its handshake); a body WebKit did not give as text (an uploaded file) is left out, and said so |
| `har export FILE N... [--as FORMAT] [-o OUT] [...]` | the same from a HAR file of any browser (Chrome's, Firefox's, Safari's, this one's): its entries by number, as `har view` lists them |

Map: where the current page can go and what it can send, listed with **nothing sent**. `web map`
reads the page only: its links (with patterns: addresses alike but for a number, `item/{n}`), its
forms with every parameter (name, type, required, choices, limits, label, hidden values; a GET as a
URL template `search?q={q}&cat={cat}`, a POST as a body template), frames (and the links in frames
of its origin), the pages it names (canonical, next, alternate, refresh), hints, what it loaded
(with methods and statuses while the developer tools are on), and links that do something
(`vote`, `delete`, `logout`: GETs not to follow just to read). `web map --probe` also tries each
thing on the page — clicks what is clickable (buttons, roles, handlers, what only its pointer says
is clickable), types into fields that suggest, submits each form with its fields filled with marks
— while the network is **sealed**, and lists what the page's scripts would have done: navigations
and new windows (stopped before they start), client-side routes (`history.pushState`, taken
back), links a click reveals, and every request (fetch, XHR, beacons, pings, WebSocket handshakes
and messages; POST, PUT, DELETE...) with its headers and body, the action that set it off, and
which field fills which parameter (`body keyword ← input#kw`, the body as a template). Then the
page is discarded, so that nothing its scripts kept back from the clicks (analytics, retries,
error reports) can go out later; the cookies, `localStorage` and `sessionStorage` its scripts
changed are put back.

| Command | |
|---|---|
| `map [--json \| --xml \| --format F] [-o FILE]` | the map of the page as it is (text by default; JSON and XML for programs: entries with `n`, `category` — navigation, request, resource, other —, `kind`, `method`, `url`, `template`, `state`, `from` / `trigger`, `params`, `mapped`, `body`, `headers`, and `patterns`, `skipped`, `notes`). `-o FILE`: into FILE, its name and entries said. Reads only: nothing is clicked or sent |
| `map --probe [--clicks N] [--time S] [--settle MS] [--similar N] [--risky] [--keep-page]` | also tries the page with the network sealed: N things at most (60), S seconds (120), MS to wait for what each sets off (400, longer while requests come, 3 s at most); of things alike (a list's cards) N each (3, forms always); logout-like ones only with `--risky` (their scripts may end the session in this browser); `--keep-page`: the page is not discarded (what its scripts kept back may then go out). Needs the page loaded and `web intercept` off; other commands that act on the page wait meanwhile (exit 1) |
| `map ... --kind K[,K] --method M[,M] --same-origin --no-resources --text TEXT` | which entries are listed: a category or a kind (`link`, `form`, `form-submit`, `route`, `new-window`, `script-navigation`, `fetch`, `api` = fetch and XHR, `beacon`, `websocket`, `sync-xhr`, `script`...), methods, the page's origin only, no resources, those with TEXT |

Intercept: the browser's requests wait for approval, as in an intercepting proxy (Burp's
*Intercept*, the Web Inspector's request interception), but inside the browser — so HTTPS needs no
certificate of a proxy's, and the agent sees each request as the page made it. While it is on, each
request the rules take is **paused** before it goes (or, with `--stage response`, its response
before the page gets it; `--stage body`, with its whole body) until the agent **sends** it (as it
was or changed), **drops** it (the page gets a network error) or **answers** it itself. The rest go
as usual. What it holds: the page's requests, its frames' and its dedicated workers' (beacons and
hyperlink pings among them) — and, held in WebKit's network process (patch 0013), a synchronous
`XMLHttpRequest`, reports (CSP's), what a service or shared worker loads itself, every hop of a
redirect (linked to the hops before),
WebSockets' opening handshakes and, with `--stage send`/`receive`, their messages each way (in
their order). It needs the developer tools and turns them on; a paused request is in `web network`
too (status `paused`), by the same number, and what was decided for it shows there and in the HAR
(`_intercepted`). Each browser (`-n NAME`) has its own network process: one's requests never pause
in another.

| Command | |
|---|---|
| `intercept [status]`, `intercept off` | the rules and how many are paused; off: those paused go as they were (`devtools off` does the same) |
| `intercept on [TEXT...] [--regex] [--case] [--type T[,T]] [--method M[,M]] [--stage STAGE[,STAGE]]` | from now on, the requests that the rules take pause: TEXT, a part of the address (any of them; any case unless `--case`; a regular expression with `--regex`), the types as `network --type` names them (`document`, `script`, `stylesheet`, `image`, `font`, `fetch`, `xhr`, `api` = both, `beacon`, `ping`, `websocket`...) or what loads them (`sync`: a synchronous `XMLHttpRequest`, `redirect`: a hop after the first, `worker`, `service-worker`, `shared-worker`), the methods; all of them without rules. `--stage`: `request` (the default) pauses before it goes (a WebSocket: its handshake), `response` when its status and headers have come and before the page gets them, `body` the same with its whole body read first (to read and change), `send` / `receive` a WebSocket's messages; `both` = `request,response`, `messages` = `send,receive`, `all`; several by commas. Again with other rules: they replace these. Also `pause` |
| `intercept list [--json]` | what is paused: number, stage (`request`, `response 200`, `body 200`, `handshake`, `send 3`, `receive 4`: a WebSocket's third message sent, fourth received), method, type, how long it waited, address, and what is unusual about it (`(synchronous)`, `(a service worker's)`, `(redirect hop 1 after #12)`, `(11 B on WebSocket #20)`). `--json`: the same as JSON (`protocol`, `paused`: id, record, stage, via `inspector` or `network-process`, kind, type, tags, method, url, page, frame, worker, hop, chain, the actions it takes) |
| `intercept show N\|TEXT [--json]` | one in detail: at the request stage what would go (method, address, the headers as WebKit made them — the network adds `Cookie`, `Host`, `Accept-Encoding` after —, query, body; who loads it, a redirect's hop and chain); at the response stage the status and headers that came (`body`: and the body); a WebSocket message's direction, number, kind and data. `--json`: all of it, bodies and binary messages as base64 |
| `intercept body N\|TEXT [FILE]` | its body as it is: a request's, a response's (at `--stage body`), a WebSocket message's data; a binary one into FILE |
| `intercept send N... [--url U] [--method M] [--header 'NAME: VALUE']... [--unset NAME]... [--body TEXT \| --body-file FILE]` | let it go, changed so: an address (relative to its own: `/api?x=1`, `?x=2`), a method, headers (`NAME:` with no value takes one off), a body. At the response stage: `[--status S] [--header ...] [--unset ...] [--mime TYPE] [--body TEXT]` gives the page the response changed: with `--body`, that body; without, its own (at `--stage response` of a request the network process holds it is read first; one the page's inspector holds gets none). A WebSocket's handshake: `--url`, `--header`, `--unset`; a message: `--body TEXT \| --body-file FILE` and `--opcode text\|binary`. Also `continue`, `forward` |
| `intercept drop N... [--error general\|access\|cancel\|timeout]` | stop it: never sent, the page gets a network error (`fetch` rejects, a document's load fails: `web info` says so); `cancel` cancels it as the page's own abort would; a response the network process holds: the page gets an error instead of it; a WebSocket's handshake: the socket fails; a message: it is not delivered (the ones after it go on). A response the page's inspector holds cannot be failed (exit 7): `respond` gives another. Also `stop`, `block`, `abort` |
| `intercept respond N... [--status S] [--header 'NAME: VALUE']... [--mime TYPE] [--body TEXT \| --body-file FILE]` | answer it here, nothing sent (a mock): status 200 unless said, the type from `--mime`, else `Content-Type`, else what the request is for (`text/html` for a document, `application/json` for `fetch`, ...); at the response stage, in its response's place. Also `fulfill` |
| `intercept wait [TIMEOUT]` | until a request pauses (or at once, if one is), seconds (30); exit 3 when none did |

N is a number from `intercept list` (or `web network`: the same; a WebSocket message has a number of
its own), `all`, or a part of the address (every paused one that has it); several can be given.
`web` reads a `--body-file` (`-`: stdin), so its path is the caller's, and sends its bytes as they
are. The answer of `send`, `drop` and `respond` comes once WebKit has taken the decision, and says
what is still paused. What WebKit cannot do with one (answer a WebSocket's handshake or message,
fail a response the page's inspector holds) is refused with exit status **7** before anything is
decided; `web --capabilities` (no browser needed) says, as JSON, which stages, kinds, actions and
changes there are and the protocol's version (2), for a program to check before it relies on them.

A command that waits on the page would wait for nothing while the page waits for the agent: `open`,
`back`, `forward`, `reload`, a `click` or `key` that loads a page, `wait` and `run` end as soon as
a request pauses (and `wait` at once while one is), `eval` as a synchronous request it makes pauses,
with exit status **6** and the paused requests listed; once they are decided, `web wait load` waits for the page again (it, too, ends at
the next pause). A load that finished while a request was paused (a `fetch` does not hold the page's
load) says so in a last line. A `run` or `eval` that ended so leaves its script running in the page
(an `eval` once the request is decided), its result lost. A paused synchronous `XMLHttpRequest` stops its page's main thread: until it is
decided, every command that needs the page (`open`, `read`, `click`, `eval`...) ends at once with
exit 6 and says so, while `intercept`, `network`, `info` and the rest answer as usual.

A proxy: where one browser's requests go (straight to the sites by default; each browser, `-n
NAME`, has its own). Every request of its network session goes through it — the pages and their
frames, workers (dedicated, shared, service), `fetch`, WebSockets, downloads, and the question
`web tz auto` asks — as WebKit's proxy settings send it: an HTTP proxy gets an `http://` request
whole and a tunnel (`CONNECT`) for `https://`, `wss://` and `ws://`; a SOCKS proxy a connection to
each host, by name (the proxy looks it up). It applies at once (WebKit stops the loads under way:
`web reload`); `web intercept`, the developer tools and the rest work as before, through it.

| Command | |
|---|---|
| `proxy [status]` | where the requests go, the hosts that go straight, the certificate authorities trusted besides the guest's |
| `proxy URL [--bypass HOSTS\|none\|default]` | through URL from now on: `http://HOST:PORT` (a bare `HOST:PORT` too), `https://` (TLS to the proxy itself), `socks5://` (`socks5h://` is the same: the proxy looks the names up), `socks4a://`, `socks4://`, `socks://` (5, else 4a, else 4); `USER:PASSWORD@` (percent-encoded) for one that asks: an HTTP proxy's Basic challenge (a 407), SOCKS 5's username and password. Shown with the password hidden. `--bypass`: the hosts that go straight, comma-separated: a name (`example.com`), its subdomains (`*.example.com`, `.example.com`), addresses (`10.0.0.0/8`, `::1`), with a port (`host:8080`); `default`: `localhost, 127.0.0.0/8, ::1` (the machine itself, as Chrome and Firefox: a proxy elsewhere cannot reach the guest's own servers); `none`: every host through the proxy. Without `--bypass` the hosts stay as they were. Also `set URL` |
| `proxy off` | straight to the sites again (also `none`, `direct`) |
| `proxy bypass HOSTS\|none\|default` | only the hosts that go straight |
| `proxy ca [FILE \| clear]` | trust the certificate authority in FILE (PEM, one or more, or DER as Burp exports it) besides the guest's, from the next TLS connection on: the one of a proxy that reads HTTPS (Burp, mitmproxy, a company's), or your own server's. Without it such a page fails with `Unacceptable TLS certificate ...; web proxy ca FILE trusts ...`. `ca`: the ones trusted; `clear` takes them out (one used already stays trusted until the browser starts again). `web` makes FILE's path whole |

The options `--proxy URL|off`, `--proxy-bypass HOSTS|none|default` and `--proxy-ca FILE` (more than
once), or `WEB_PROXY`, `WEB_PROXY_BYPASS`, `WEB_PROXY_CA` (`FILE[:FILE...]`), give a browser its
proxy from its start, before `--timezone auto` asks where its address is; to a running browser the
options apply as `web proxy` would (unchanged ones change nothing). A load that fails through a
proxy says so (`failed to load URL: Could not connect to proxy server 127.0.0.1: Connection refused
(through the proxy http://127.0.0.1:8199: web proxy)`); a proxy that wants a user and password, or
refuses the ones given, fails the load: `the proxy http://agent:****@127.0.0.1:8101 refused the user
and password given (407 Proxy Authentication Required): web proxy SCHEME://USER:PASSWORD@HOST:PORT`.
`web --capabilities` describes it (`proxy`).

Browser options, before the command (`web --user-agent chrome open example.com`): a browser that
command starts gets them; one running already gets the settings among them (`--user-agent
PROFILE|UA`, `--header 'NAME: VALUE'`, `--header-for HOST 'NAME: VALUE'`, `--lang LANGUAGES`,
`--timezone ZONE|auto`, `--humanize on|off`, `--inject FILE`, `--devtools`, `--proxy URL|off`,
`--proxy-bypass HOSTS`, `--proxy-ca FILE`; the headers, the scripts and the certificate
authorities can be given more than once), and says the
others are for its start (`--ephemeral`: no cookies, storage or history kept;
`--ignore-tls-errors`; `--size WxH`). A browser's first settings can also come from the
environment of the `web` that starts it: `WEB_USER_AGENT` (a profile or a user agent),
`WEB_HEADERS` (lines `NAME: VALUE`), `WEB_LANG`, `WEB_TIMEZONE`, `WEB_HUMANIZE`, `WEB_DEVTOOLS` (`1`, or the bodies kept: `text`,
`all`, `none`), `WEB_PROXY`, `WEB_PROXY_BYPASS`, `WEB_PROXY_CA`; options say last. `WEB_BROWSER_ARGS` adds options (words) to a browser `web` starts.

Exit status: 0 done, 1 failed, 2 usage, 3 timed out, 4 not found, 5 no browser, 6 requests
are paused for the agent's approval (`web intercept`), 7 not supported (`web --capabilities`). Dialogs
(`alert`, `confirm`, `prompt`) are accepted and their text kept for `info`; a site that asks for a
user and password (HTTP authentication, 401) is not answered: the page shows the site's answer, as
a browser whose dialog was closed (WPE would keep the load waiting for an answer); permission requests
(location, notifications, camera) are denied; what the page would open in a new window opens in
the same one; downloads go to `~/Downloads`. By default the browser says it is WebKit on desktop
Linux (`X11; Linux x86_64`: the guest's own `wasm` is a platform sites do not know).

The browser is also an ordinary program on the display: `gui list`, `gui view web`,
`gui click web X Y`, `gui logs web` (its console messages) all work.

## How it works

- **One program, three kinds of process.** WebKit keeps its process model: the UI process (the
  browser, `browser/browser.c`), the network process, a web process per site. The guest cannot
  load libraries, so `wpe-browser` is all of them, statically linked (`browser/main.cpp` picks by
  the name it is run as; the injected bundle is linked in too, patch 0008), and WebKit starts its
  processes with `posix_spawn` (GLib's, which needs no `fork`). The browser asks for WebKit's
  `DocumentBrowser` cache model: no cache of processes for sites left behind and nothing started
  ahead (patch 0009), the two pages before kept for `back` — at most three web processes.
- **Calls through pointers of another type.** C code built for GLib calls functions through
  pointers of other types all the time (a `gboolean` function as a `GChildWatchFunc`, an
  interface init without its second parameter, a `GDestroyNotify` as a `GClosureNotify`); native
  code gets away with it, WebAssembly traps. Three layers: the casts that can be fixed where they
  are, found with `tools/check-fpcasts.py` and `tools/fpcast-scan.py` (clang's
  `-Wcast-function-type-strict`, kept where the *wasm* signatures differ), are fixed (patches to
  GLib, libsoup, glib-networking, WebKit, WebKit's IPC generator); the places where GLib calls
  what a program registered (signal handlers, closures, weak and toggle notifies, `GTask`
  callbacks, `GSource` callbacks) call it through `ffi_wasm_call` of the add-on's libffi
  (`ffi/`), which reads the function's real type from the program's own table
  (`/proc/self/exe`) and calls it as that, leaving out what it does not take; and every GLib
  signal goes through the generic (libffi) marshaller.
- **Shared memory without shared memory.** Each guest process is a WebAssembly memory of its own:
  nothing can be mapped into two of them. A `SharedMemory` is a file in memory (`memfd_create` is
  emulated with an unlinked `/dev/shm` or `/tmp` file) whose mapping is a copy, written back when
  it is unmapped and when a handle is made for another process (patch 0003). That is right for
  everything WebKit shares once (IPC messages larger than 4 KB, images, resources); the frames of a
  page, which the web process draws into the same buffers again and again, are written to the file
  after each frame and read again by the UI process when it gets the frame.
- **Rendering on the CPU.** No GPU and no EGL: the web process makes no EGL display and renders
  without compositing (`NonCompositedFrameRenderer`: Skia on the CPU into shared-memory buffers,
  patch 0004).
- **The display.** A WPE platform backend of our own, `collabo` (patch 0005,
  `Source/WebKit/WPEPlatform/wpe/collabo`): each toplevel is a canvas of the display server,
  frames go there as their damaged rectangles, and the server's input comes back as WPE events —
  pointer, wheel, keys (X11 keysyms), the input method's composition and commit (Hangul with
  `gui type --ime`), focus, hover, cursors, the clipboard. A frame is rendered when the server
  says it is on the canvas, which paces the web process to what the display takes.
- **JavaScript.** JavaScriptCore with its C interpreter (CLoop; nothing can be compiled at run
  time), JSVALUE32_64, the system allocator. Its garbage collector scans the stack conservatively,
  but WebAssembly keeps a function's values in locals it cannot see, so a collection never starts
  inside an allocation: it is asked for there and runs from a timer of the run loop, with nothing
  but the run loop below it (patch 0002); only an allocation far past its budget without the run
  loop getting a turn collects on the spot.
- **Headers on every request.** WebKit has no API to add headers to all of a page's requests
  from the UI process, but its web process extensions see each request as it leaves
  (`WebKitWebPage::send-request`) and can change its headers. The guest cannot load an extension,
  so the browser's (`browser/extension.c`) is linked into the program and WebKit calls it when a
  web process starts (patch 0010). The browser gives each new web process the header rules with
  its initialization data and sends the running ones a message when they change. Cookies are the
  network process's (its cookie jar replaces a Cookie header): `web cookie` goes to the cookie
  manager.
- **Agents' input** is not a separate path: `web click` finds the element (`browser/target.js`),
  scrolls it into view and sends pointer events to the view as the display would; `type` and
  `key` send key events. WebKit's UI process queues key events (one at a time, each after the page
  took the one before) apart from pointer events, so a command waits until the page has seen its
  input (a script counts it at the window) before it answers or the next one acts: a click cannot
  overtake the keys typed before it.
- **Developer tools.** WebKit's own records the network for its Web Inspector: the inspector's
  backend in each page process (the Network, Page and Worker domains) sees every request, and the
  network process gives it what went over the wire (the request's final headers, the timings,
  the connection, the sizes) while a frontend is connected. Its frontends are a web page (the Web
  Inspector, as large as an application) or one at the far end of the remote inspector, which this
  build leaves out; patch 0011 gives the program a frontend of its own instead, three C functions
  (`webkit_web_view_connect_inspector_frontend`, `webkit_inspector_frontend_send`,
  `webkit_inspector_frontend_disconnect`) that pass the protocol's messages as text. The browser
  hands them to `browser/devtools.js`, which runs in a JavaScript context of the UI process's own
  (not the page's), keeps each request as a HAR entry as the Web Inspector's HAR export makes it,
  asks for the response bodies as they finish, and writes the listings. A page that goes to
  another site gets another process, so another target: the frontend asks WebKit to pause each new
  target before it loads anything (`Target.setPauseOnStart`) and resumes it once the recording is
  on in it. A target takes messages only while the page has a process: before the first load and
  after a crash the browser connects once the next load is asked for (the frontend's messages then
  come before the load's own requests, which wait for a policy decision).
- **Intercept** is the Web Inspector's own request interception, which WebKit has in its page
  processes (no patch): with the Network domain's interception on and an intercept for any address
  (`Network.setInterceptionEnabled`, `addInterception`, per stage), a page's process holds each
  request it is about to hand the network process (`WebLoaderStrategy::scheduleLoad`) and each
  response before its resource sees it (`WebResourceLoader::didReceiveResponse`) and tells the
  frontend (`requestIntercepted`, `responseIntercepted`). devtools.js decides which wait for the
  agent (the rules: address, type, method) and lets the others go at once, and turns the agent's
  decision into the protocol's command: `interceptContinue`, `interceptWithRequest` (address,
  method, all the headers, the body as base64), `interceptRequestWithError`,
  `interceptRequestWithResponse`, `interceptWithResponse`. A target the page goes to is paused at
  its start already (as for the recording): the interception is on in it before it loads anything.
  While the interception is on WebKit takes nothing from its memory cache and starts no preloads
  (each use is a request of its own).
  The browser learns from devtools.js, after the inspector's messages, that a request paused, and
  ends the waits on the page from its run loop.
- **Intercept in the network process.** What the page's inspector does not hold goes through WebKit's
  network process: a synchronous load (the web process waits on it in a synchronous message),
  reports (`PingLoad`; beacons and `<a ping>` are the page's own keepalive loads in WebKit2, its
  inspector holds them), the loads of service and shared workers (processes of their own,
  with no inspector here), each hop after a redirect, WebSockets. Patch 0013 holds them there, at the
  two places every one passes: `NetworkDataTaskSoup` (an HTTP hop just before libsoup sends it, a
  response before its client gets it, with its body read into memory first if asked) and
  `WebSocketTaskSoup` (the handshake before it connects, each message each way, in order behind the
  ones held before it). The loaders say who loads (`NetworkLoadParameters::collaboContext`: the
  page's and frame's ids, the resource's id — the inspector's request is `0.<id>` on the target
  `page-<id>` —, the worker, the destination, synchronous or not); the hooks are four C functions the
  program links in (`browser/netintercept.c`): the network process connects at its start to a
  socket the browser made (`$WPE_BROWSER_NET_SOCKET`: `NAME.network` beside its `NAME.sock`, inherited), takes the
  settings (what to hold: the stages the rules ask for), sends what it holds as JSON lines and gets
  the decisions back; held work waits on the run loop, so nothing blocks — a paused synchronous
  `XMLHttpRequest` stops only its page. devtools.js applies the rules, joins what the network process
  tells of with the inspector's records (by those ids; a beacon's and a WebSocket's by page and
  address), links a redirect's hops, and records what service and shared workers load and where a
  service worker's answers came from (`ServiceWorkerFetchTask` sees the response's source before
  marking it the worker's: CacheStorage, one it made, the network). A request the network process
  holds is not held by the inspector too: the page's own first hops are left to the inspector
  (which holds them before the cache), the rest to the network process.
- **A map with nothing sent.** `web map` is `browser/map.js` in the browser's own JavaScript world
  (the page's DOM, none of its variables: the page sees nothing). `--probe` seals the network first:
  devtools.js asks the network process (patch 0013) to hold every HTTP hop, WebSocket handshake
  and message sent, with the `Seal` bit, which also holds CORS preflights and preconnects (both of
  which interception otherwise lets go) and has `NetworkConnectionToWebProcess::prefetchDNS` look no
  name up — every way a page's request leaves passes there. What is held is recorded and kept (a
  preflight is answered with a permissive response, `Access-Control-Max-Age: 0`, so the request it
  is for comes too; a synchronous XHR and a preconnect fail at once; a message is dropped, so the
  next one shows) and fails at the end. Navigations and new windows are stopped in the browser's
  `decide-policy` and `create` handlers (and recorded with their method and kind); a route is seen
  as a new back/forward item and taken back with `history.back()`. map.js tries each thing with
  synthetic events (pointer, mouse, `click()`, `input`, `requestSubmit`), fills fields with marks
  that pass their constraints (`type`, `pattern`, lengths), takes a form's data from its `formdata`
  event, and finds the marks again in what would be sent. At the end the browser ends the page's
  process (`webkit_web_view_terminate_web_process`: no unload handler runs), so nothing it queued
  can be sent later, then lets the held requests fail, and puts back the cookies its scripts
  changed (a diff of the cookie manager's before and after); map.js has put back its storage.
- **A proxy per browser.** `web proxy` gives WebKit's network session its proxy settings
  (`webkit_network_session_set_proxy_settings`: a `GSimpleProxyResolver` in the network process,
  libsoup's session aborted so the next requests take it); each browser has its own network process,
  so its own proxy. libsoup speaks to an HTTP proxy (whole URLs, `CONNECT`), GIO to an HTTPS or SOCKS
  one (`GHttpsProxy`, `GSocks5Proxy`...). Two libsoup patches: 0003 answers a 407 with the proxy
  address's user and password without making the message's own address the proxy's (libsoup did:
  the request went to the proxy itself), once, and forgets a proxy's credentials when the proxy
  changes; 0004 tunnels a `ws://` WebSocket through an HTTP proxy (`CONNECT`, as Chrome and Firefox
  do) instead of asking the proxy for `GET ws://...`, which proxies refuse. A 407 libsoup did not
  answer reaches the browser's `authenticate` handler, which refuses it (the load fails, saying why).
  The certificate authorities of `web proxy ca`: the TLS backend checks a chain against an OpenSSL
  store made at its start from the guest's bundle and the folders of `SSL_CERT_DIR`, where OpenSSL
  looks up an issuer it does not know by its name's hash each time; the browser puts its own folder
  (`NAME.ca` beside its socket, emptied at the start and the end) first there before WebKit starts
  its network process, and `ca FILE` writes each certificate into it as `HASH.N` (`browser/tls.c`).
- **Compiled once per computer.** The browser is 170 MB of WebAssembly; compiling it takes the host
  about 20 s. The engine keeps large compiled programs on disk (`addons/mod` 0012:
  `~/.cache/collabo-core/programs`), so that is paid once per computer and version of the
  browser, and later sandboxes start it in about a second.

What it takes (an aarch64 host, 6 cores; `tests/run.sh` and a few public sites):

| | |
|---|---|
| the browser's first start on a computer | ~20 s (compiling it), then ~1 s in every sandbox |
| a simple page | well under a second |
| the developer tools on | little: English Wikipedia articles 0.6–1.3 s off, 0.5–1.9 s on (with the bodies of text: ~1.7 MB a page kept); `web network`, `web har` (12 MB) well under a second |
| Hacker News, MDN, GitHub, X | 1–2 s; Korean Wikipedia, Naver, BBC, YouTube, Namuwiki 2–7 s; CNN ~25 s |
| the engine's memory | ~1 GB with the add-on booted, ~1.7 GB after a few sites (3 web processes) |

## Not taken for a robot

Sites and search engines turn away what they take for a robot: by what the browser says it is,
by whether that agrees with what it does, by how its input arrives, by its network traffic. The
browser takes the way [Camoufox](https://github.com/daijro/camoufox) takes for Firefox — the
browser is what it claims, from the inside, and a person drives it — to WebKit:

- **The identity is answered natively.** The default is what the engine is: Safari 26 on a Mac.
  WebKit itself answers `navigator.platform`, `vendor`, `hardwareConcurrency`, `maxTouchPoints`,
  `screen.*` (and the CSS media queries that read the screen), `outerWidth`/`outerHeight`,
  `screenX`/`screenY` and the time zone (WebKit patch 0012: a store in WebCore that each web
  process's extension fills, `webkit_collabo_identity_set`) — so a page sees native getters
  (`function platform() { [native code] }`), the same values in its workers, and no script of
  the browser's. The machine is a real one: a screen from Camoufox's recorded devices (at a
  scale of 1, as the browser draws) that holds the page's window, the window placed on it with
  Safari's bars around the page, Safari's rule for cores (4, or 8); drawn by a seed the browser
  keeps, so it is the same machine every visit. Safari's languages (one to pages, `ko-KR,ko;q=0.9`
  to servers); `web tz auto` puts the clock where the address is, as Camoufox's geoip does. The
  display says it has a mouse and a keyboard (`(pointer: fine)`, `(hover: hover)`).
- **Nothing of the browser's in the page.** Its own scripts (reading, finding targets, counting
  input, recognizing checks) run in a JavaScript world of their own (`AGENT_WORLD`), as Camoufox's
  isolated world: they share the DOM, not the page's globals or prototypes, so the page sees no
  variable, attribute (the numbers of `web read` stay in that world) or listener of theirs and
  cannot change what they call. `eval`/`run --isolated` give the agent the same.
- **Input as a person gives it** (`browser/human.c`, `web humanize`). Every action's events are
  planned, then sent at their times: the pointer's path to a point near the element's middle (a
  minimum-jerk reach along a gently bent line, as long as Fitts's law says, sometimes past a far
  target and back; a report every 8-10 ms, whole pixels), the rest before the press, the press
  held, the keys held and spaced, Shift around a capital, the wheel in strokes of notches —
  drawn from the distributions Camoufox's input is fitted to (recordings of people: a click held
  78/96/125 ms, keys 95-125 ms held and 129-235 ms apart...). A page that watches how input
  arrives sees trusted events with a person's rhythm.
- **Safari's network traffic.** A robot check compares the user agent with the TLS ClientHello and
  the HTTP/2 connection. The browser's are Safari 26's on macOS (from curl-impersonate's capture):
  its cipher suites and their order, GREASE (RFC 8701) where Safari puts it, its extensions in its
  order, X25519MLKEM768 and X25519 key shares, its signature algorithms, zlib-compressed
  certificates, `h2`/`http/1.1` (the add-on's own OpenSSL 3.5 with `patches/openssl`, set up by
  glib-networking patch 0003): JA4 `t13d2013h2_a09f3c656075_…`; HTTP/2's SETTINGS
  (`2:0;3:100;4:2097152;9:1`), window (10420225), pseudo-header and header order, `priority: u=0, i`
  on documents (libsoup patch 0002).
- **Robot checks** (`browser/challenge.js`, `web challenge`): Cloudflare's interstitial and
  Turnstile (also in a closed shadow root: found by its response field), reCAPTCHA, hCaptcha,
  DataDome, HUMAN's press and hold, AWS WAF, Akamai's refusals, search engines' checks. `solve`
  waits for what passes by itself, clicks a checkbox once WebKit's picture of the view shows it
  (a widget still at work takes no clicks), holds a button for 9-12 s with the hand not quite
  still. `web search` moves on from an engine that shows a check.

## Limits

- **Speed.** JavaScript is interpreted, in WebAssembly: script-heavy applications (editors, maps,
  large single-page apps) are slow, and some will time out.
- **No video or audio, no WebGL, no WebAssembly, no WebRTC**, no PDF viewer, no spell checking,
  no XSLT. Fonts: DejaVu and Nanum Gothic only (pages' web fonts load as usual). A page or robot
  check that needs WebAssembly does not work (AWS WAF's, Amazon's, does not: its proof of work is
  JavaScript, and passes in a few seconds).
- **Pages that draw themselves later.** `open` answers when the document has loaded; a single-page
  application may still be filling itself in (Reddit: its splash for a few seconds more) —
  `web wait text …` or `web wait selector …` waits for what is wanted.
- **The clock.** Certificates are checked against the sandbox's clock (the host's). A host whose
  clock is days off fails on many HTTPS sites; the error says what time the sandbox thought it
  was. A stapled OCSP response outside its validity period is left out rather than failing the
  connection, as browsers do (glib-networking patch 0002).
- **Another browser's user agent** changes what sites are told, not what the engine can do: a
  site that tests for a feature WebKit lacks here (WebAssembly, WebGL) still finds it missing,
  JavaScriptCore behaves as itself, and the network traffic stays Safari's (TLS, HTTP/2).
  `safari` (the default) is the consistent choice; client hints (`Sec-CH-UA`) go to https sites
  only; `oscpu` and `userAgentData` are scripts in documents, not in workers.
- **Robot checks.** No WebGL (a real Safari has it) and no WebAssembly are what a thorough
  fingerprinting script still finds; a picture puzzle (reCAPTCHA's, hCaptcha's, DataDome's) is
  left to the agent; the guest's fonts are Linux's (DejaVu, Nanum), whatever the identity says.
- One page per browser (popups open in it); start more browsers with `-n NAME`.
- **The developer tools** see the page's requests, its frames' and its dedicated workers', and
  (from the network process) what service and shared workers load themselves — those without
  timings or kept bodies — and where a service worker's answers came from; not the browser's own
  (favicons, downloads). A
  redirect's hop has no detailed timing (as in the Web Inspector). A request body is what WebKit
  gives as text (UTF-8, else Latin-1): a form's, JSON, text; not files an upload reads from disk. While they are on, each page process keeps the
  bodies it loaded for them (WPE's inspector keeps up to 50 MB), and the browser what it was asked
  to keep. Everything is in memory: `web har` saves it.
- **Intercept** holds what the browser loads over HTTP(S) and WebSockets: documents (also of
  another site), frames, scripts, styles, images, fonts, `fetch`, `XMLHttpRequest` (also
  synchronous), beacons and pings, workers' requests (a service worker's own fetches too), each hop
  of a redirect, WebSocket handshakes and messages. Not `data:`, `blob:` or `file:` addresses, CORS
  preflights, nor (at `--stage body`) a response the network process serves from its disk cache;
  what a service worker answers from its CacheStorage or makes itself is no request: it is
  recorded and marked so, not held. A response at `--stage response` pauses before its body has
  come; `--stage body` reads it first (32 MB at most: a larger one pauses without it). A response
  the page's inspector holds (the page's own loads at `--stage response`) cannot be dropped. A
  request's headers at the request stage are WebKit's (the network process adds cookies after: a
  `Cookie` header put on is the jar's). A document answered by the page's inspector has the type
  `--mime` says, without a charset (a page that is not ASCII says `<meta charset="utf-8">`); one
  the network process answers is UTF-8 when nothing says otherwise. A WebSocket's handshake or
  message cannot be answered here (exit 7), only sent on (changed) or dropped. Nothing pauses on
  its own end: a paused request waits until decided, `intercept off`, `devtools off`, or the page
  or worker goes (a navigation gives its requests up; a paused synchronous request must be decided
  first, its page waits for it).
- **A proxy** is one for all of a browser's requests: no proxy auto-config (PAC) file, no proxy per
  scheme or per site other than the hosts that go straight. Its credentials go in its address (an
  HTTP proxy's Basic challenge, SOCKS 5's username and password); a site's own HTTP authentication
  (401) is not answered. `<link rel="dns-prefetch">` hints are still looked up by the guest's own
  resolver (WebKit asks the system's proxy settings there, not the browser's: names only, no
  request goes). A certificate authority taken out (`proxy ca clear`) stays trusted where it was
  used already, until the browser starts again; trust is the browser's alone (`curl` and the
  rest of the guest are not changed). `web network export` writes commands without the proxy (curl:
  add `-x URL`).

Debugging: `WPE_BROWSER_DEBUG=1` (in the environment of the first `web` command, which starts the
browser) logs loads and waits to `gui logs web`; a crash of any of its processes is reported by
the engine on its stderr with the program's frames by name (`a guest program trapped`; an `abort`
traps too, so that it says where). `WPE_WASM_KEEP_NAMES=0 tools/browser.sh` builds without the
names (45 MB smaller).

## Building

```sh
./build.sh userspace python         # musl, compiler-rt; zlib, OpenSSL, sqlite for the guest
addons/wpe/build.sh                 # or python3 addons/build.py build wpe
```

The WebKit source is the release tarball unpacked at `../org/wpewebkit-2.54.1` (`WK_SRC`); it is
exported into `build/src/webkit` and never modified. The host needs clang-19 and lld-19, python3,
perl; the build makes its own ruby, gperf, meson, unifdef and a host GLib (`build/host`). A first
build takes hours on 6 cores and about 6 GB of `build/`.

| Stage | |
|---|---|
| `host` | the build's tools (`tools/host-tools.sh`) |
| `deps` | libc++, the compat library, libffi (`ffi/`), GLib, libsoup, glib-networking, OpenSSL 3.5 (its own: zlib, Safari's ClientHello), ICU, HarfBuzz, FreeType, fontconfig, libxml2, libpng/jpeg/webp, nghttp2, libpsl, brotli, libgcrypt, libepoxy, libxkbcommon for wasm32, static (`tools/deps.sh`, sources and hashes in `sources.lock`, patches in `patches/<name>/`) |
| `webkit` | WebKit with `patches/webkit/*` (`tools/webkit.sh`): CLoop, Skia, no JIT, no media, the collabo display |
| `browser` | `wpe-browser.wasm`, `web.wasm` (`tools/browser.sh`) |
| `cpio` | `out/wpe.cpio`, the fonts, `out/licenses` |

`tests/run.sh` boots the runtime with the add-on and runs `tests/guest.sh` against pages served
in the guest (`tests/server.py`: `tests/site`, and `/headers`, which answers with the headers it
got): the guide for agents (all of it, its topics, parts by their first letters, an unknown
topic, no browser started); opening, reading, Korean text, typing, selecting, clicking, following a link, back, keys,
scrolling, a screenshot, a failed load; `--screenshot` on each kind of action (the ring at the
point and the caption read back from the PNG, a scroll's arrow, a missing folder, a browser
without the display, one whose display forbids pictures); the headers, user agent and languages a page and its
`fetch` send, the page's `navigator`, cookies, an injected script, JavaScript files (`tests/js`:
a result, an error's line, stdin, a timeout), the history (also after a restart), options at a
start and for a running browser, settings from the environment; the identity (Safari's by default,
native getters, a worker's `navigator`, a screen that holds the window, `(pointer: fine)`, Safari's
languages and `Accept-Language`, a seed kept, a time zone in `Date` and `Intl`, a wrong one), the
browser's own scripts out of the page's world (no marks, no globals; `--isolated`), human input as
`site/events.html` records it (a path before the click, held buttons, spaced keys, wheel notches;
all at once with humanize off), robot checks (none; a Cloudflare-like checkbox drawn late in a
closed shadow root, clicked once it shows; a press-and-hold button held), `search` with an unknown engine; the developer tools (`site/net.html`
and the server's `/api/data`, `/api/echo`, `/redirect`, `/pixel.png` and `/ws`, a WebSocket):
listing, filtering, a request in detail (headers as sent with cookies, query, POST body, timings),
bodies, searching (text, headers only, a regular expression in WebSocket messages, case, a type, no
match, a HAR file), a WebSocket's messages, a worker's request, a HAR file (checked entry by entry) and
viewing it, requests exported (a POST as curl, run with the guest's curl; all the fetches as one
script; as Python, run; as the raw message, sent over a socket; as fetch, run in the page by `web
run`; as Node.js and `.http`, sent here by Node and Python's `http.client` to the test server; two
as a HAR; from a HAR file; without cookies; a WebSocket; a wrong format; no such request), a navigation to another site (another process), watching, off, on from a browser's
start, after the page's process crashed; intercept (`site/hold.html` and its requests one after the
other): a document paused (`open` ends with 6), listed and shown, sent; a fetch sent to another
address, a POST sent with another body and a header (the server echoes them), one dropped (the
page's `fetch` rejects), one answered here (201); the page's results; their records and HAR entries;
the response stage (shown, not droppable there: exit 7, sent changed: the page gets the new body); a worker's
request; a click whose fetch pauses (`click` ends with 6); a `run` ended by its pause; a document answered from a file; off and `devtools off`
releasing a paused document; in the network process (`site/more.html`, `site/sw/`; the server's
`/api/seen` says what reached it, so a held request must not be there yet and a dropped one never):
`web --capabilities`; a synchronous `XMLHttpRequest` paused (`eval` ends with 6, `read` at once,
`network` answers), its JSON and body, sent with another header and body; a beacon dropped, another
sent to another address; a redirect's next hop held after the first went (its chain), sent
elsewhere; a WebSocket's handshake (not answerable: 7) sent with a header to another path; its
messages each way: text changed both ways, a binary one's bytes read and sent, the answer dropped,
the order kept; a response with its body read, replaced, dropped (the page's `fetch` fails), its
own body kept with a header added; another browser's (`-n other`) synchronous request not held;
a page move while a synchronous request is paused (exit 6 at once, then dropped); a service
worker's own request held and sent changed, its answers from CacheStorage, made by it and fetched
marked in the recording; a proxy (`tests/proxy.py`: HTTP, `CONNECT`, SOCKS 4/4a/5, Basic and SOCKS 5
credentials, logging what it forwarded; the server also over HTTPS with a certificate of
`tests/certs/ca.pem`): a page, a `ws://` WebSocket in a tunnel, HTTPS refused until `proxy ca` (DER),
`wss://`, another browser and the bypassed loopback straight, `socks5h` with the name, `socks4`, a
proxy wanting credentials, wrong ones (no retries), right ones (HTTP, HTTPS, WebSocket, SOCKS 5),
the password hidden, a site's 401 shown, an intercepted request sent through it, a proxy down, off,
from the environment and as an option to a running browser, `--capabilities`; closing. The Dart
package's `web tools` test (`dart/collabo_core/test`) drives the same through `WebTools`, with a
runtime that has the add-on in `app/images/addons`.

## Patches

`patches/webkit/` (to the release; `tools/save-patches.sh` writes them from `build/src/webkit`):

| Patch | |
|---|---|
| `0001-build-for-wasm32` | WPE's libWPEWebKit as a static library on wasm32; double-conversion, SIMDe and Skia/skcms (no `musttail`) know wasm; `size_t` is `unsigned long` there (JSC's options, `RawHex`); xdgmime's globals that clash with GIO's copy renamed |
| `0002-jsc-collect-from-the-run-loop-on-wasm` | the heap asks for collections from allocations and runs them from a run-loop timer |
| `0003-shared-memory-between-processes-without-shared-memory` | `SharedMemory` as a memory file, written back when shared; `flushForSharing` / `reloadFromSharer` for the frames |
| `0004-cpu-rendering-without-egl` | no EGL library: no EGL display, no compositing, render on the CPU |
| `0005-wpe-platform-collabo-display` | the `collabo` WPE platform (display, toplevel, view, keymap, input method, clipboard) |
| `0006-callbacks-take-what-they-are-called-with` | interface init functions with the two parameters GLib passes; xdgmime's directory callback |
| `0007-ipc-complete-argument-types-before-taking-handler-addresses` | the IPC generator completes a message's argument types before the handler's address is taken (else clang gives the address no real signature and the call traps) |
| `0008-injected-bundle-linked-in` | the injected bundle's entry point when it is linked into the program |
| `0009-process-cache-and-prewarming-follow-the-cache-model` | the web process cache follows a cache model set after the start; no process started ahead below `PrimaryWebBrowser` |
| `0010-web-process-extension-linked-in` | a web process extension linked into the program: its entry point (`webkit_web_process_extension_initialize_with_user_data`) is called with the initialization data whether or not a directory of extensions is set |
| `0011-inspector-frontend-in-the-program` | an inspector frontend of the program's own on a web view's inspector controller (as the automation's passthrough channel): the protocol's messages as text to a C callback and from the program (the developer tools) |
| `0012-identity-answered-natively` | who the browser says it is, answered by WebCore: a store in `NavigatorBase.cpp` (`webkit_collabo_identity_set`, any thread) that `navigator.platform`, `vendor`, `hardwareConcurrency`, `maxTouchPoints` (`Navigator.cpp`), the screen (`PlatformScreenWPE.cpp`: `screen.*`, media queries) and the window (`WebChromeClient::windowRect`: outer size, `screenX`/`screenY`) read; the time zone through WTF's override |
| `0013-network-process-interception` | `web intercept` in the network process: `NetworkDataTaskSoup` holds each HTTP hop before it goes and each response before its client gets it (its body read first if asked; answered, changed or failed there), `WebSocketTaskSoup` the handshake and the messages each way; the loaders say who loads (`collaboContext`: page, frame, resource, worker, kind); `ServiceWorkerFetchTask` tells where a worker's answer came from; the hooks (`CollaboNetIntercept.h`) are weak C functions the program provides (`browser/netintercept.c`); sealed (`Seal`, `web map --probe`): CORS preflights and preconnects are held too and `NetworkConnectionToWebProcess::prefetchDNS` looks no name up |

The libraries': `glib/` 0001 (no libatomic on wasm32), 0002 (function pointer casts), 0003
(registered callbacks called as what they are: closures, notifies, `GTask`, signals through
libffi), 0004 (`GSource` callbacks likewise); `libsoup/` 0001 and `glib-networking/` 0001
(function pointer casts); `glib-networking/` 0002 (stale stapled OCSP responses left out), 0003 (Safari's ClientHello: its
cipher suites, groups and key shares, signature algorithms, SCTs and zlib certificate compression
asked for, `SSL_CTX_set_client_hello_safari`; `WPE_TLS_HELLO=openssl` for OpenSSL's own);
`libsoup/` 0002 (HTTP/2 as Safari speaks it: SETTINGS, windows, ALPN `h2`/`http/1.1`, header
order, `priority`), 0003 (a proxy's credentials from its address: the 407 answered without the
message's address becoming the proxy's, once; forgotten when the proxy changes), 0004 (a `ws://`
WebSocket through an HTTP proxy in a `CONNECT` tunnel); `openssl/` 0001 (a ClientHello in Safari's shape: GREASE in cipher suites,
groups, key shares, versions and two extensions, Safari's extension order, the uncompressed point
format, `rsa_pss_rsae_sha384` twice and `rsa_pkcs1_sha1` offered);
`libgpg-error/` 0001 (the lock type of wasm32's musl: a lock of no size aborted every process
that used libgcrypt).

Outside the add-on, the browser relies on the engine and kernel changes of `addons/mod`: 0008
(futexes keyed by process: WebKit's processes are the same program), 0009 and 0010 (a trap in a
guest program — a failed `RELEASE_ASSERT`, a stack overflow, a call through a pointer of another
type — ends that program, not the machine), 0011 (`WebTools` in the Dart package) and 0012
(large programs compiled once per computer, and the compiler's memory given back).

## Licenses

WebKit: LGPL-2.1 and BSD (`out/licenses`); Skia: BSD; GLib, libsoup, glib-networking: LGPL-2.1;
the other libraries their own (copied to `out/licenses`); DejaVu fonts: Bitstream Vera license;
Nanum Gothic: SIL OFL 1.1; OpenSSL: Apache-2.0. The machines' screens in `browser/browser.c`
come from Camoufox's recorded device presets (MPL-2.0), as do the human input's figures
(`browser/human.c`). The add-on's own code (`browser/`, `compat/`, `ffi/`, `tools/`): as
collaboCore (GPL-3.0); the collabo WPE backend in patch 0005: BSD-2-Clause, as the WebKit files
around it, and the display's client library it compiles in (`tools/gui/client`): MIT.
