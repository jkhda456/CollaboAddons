// the scripts of tests/site/map.html: what web map --probe finds by trying the page
const out = document.getElementById("out");
const on = (id, f) => document.getElementById(id).addEventListener("click", f);
document.querySelectorAll(".card").forEach(c => c.addEventListener("click", () => { location.href = "/item/" + c.dataset.id; }));
on("open-win", () => window.open("/popup.html?x=1", "_blank"));
on("route", () => { history.pushState({}, "", "/spa/route-a"); out.textContent = "route a"; });
on("post", () => fetch("/api/any?from=post", { method: "POST", headers: { "Content-Type": "application/json", "X-Token": "abc" },
                                               body: JSON.stringify({ k: "v", n: 1 }) }));
on("cors", () => fetch("http://localhost:8000/api/any?from=cors", { method: "PUT", headers: { "Content-Type": "application/json" },
                                                                   body: JSON.stringify({ put: true }) }));
on("xhr", () => { const x = new XMLHttpRequest(); x.open("GET", "/api/any?from=xhr"); x.send(); });
on("beacon", () => navigator.sendBeacon("/api/beacon?from=beacon", "b=1"));
on("ws", () => { const s = new WebSocket("ws://127.0.0.1:8000/ws2"); s.onopen = () => s.send("hi"); });
on("sync", () => {
    const x = new XMLHttpRequest();
    try { x.open("GET", "/api/sync?from=sync", false); x.send(); out.textContent = "sync " + x.status; } catch (e) { out.textContent = "sync failed"; }
});
on("del", () => { if (confirm("Delete item 31?")) fetch("/api/any?item=31", { method: "DELETE" }); });
on("logout", () => { document.cookie = "session=; Max-Age=0"; fetch("/api/any?logout=1", { method: "POST" }); });
on("jslink", e => { e.preventDefault(); location.assign("/js-link?id=5"); });
on("jsformlink", () => document.getElementById("hidden-form").submit());
on("menu-btn", () => {
    const menu = document.getElementById("menu");
    menu.classList.toggle("open");
    if (!menu.querySelector("[href='/menu/three']"))
        menu.insertAdjacentHTML("beforeend", " <a href=\"/menu/three\">Menu three</a>"); // made by the click: a link the probe reveals
});
document.getElementById("jsform").addEventListener("submit", e => {
    e.preventDefault();
    fetch("/api/any?from=jsform", { method: "POST", headers: { "Content-Type": "application/json" },
                                    body: JSON.stringify({ keyword: document.getElementById("kw").value, page: 1 }) });
});
document.getElementById("suggest").addEventListener("input", e => fetch("/api/any?suggest=" + encodeURIComponent(e.target.value)));
// like analytics: what was clicked, sent in batches and when the page goes (a probe's clicks must never reach the site)
const queue = [];
document.addEventListener("click", e => queue.push(e.target.id || e.target.className || e.target.tagName));
setInterval(() => { if (queue.length) navigator.sendBeacon("/api/beacon?analytics=batch", JSON.stringify(queue.splice(0))); }, 2000);
addEventListener("pagehide", () => { if (queue.length || sessionStorage.clicked) navigator.sendBeacon("/api/beacon?analytics=unload", JSON.stringify(queue)); });
document.addEventListener("click", () => { sessionStorage.clicked = "1"; localStorage.lastClick = String(Date.now()); });
