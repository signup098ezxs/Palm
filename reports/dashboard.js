// The developer's page. It holds no data: it asks for the key and reads everything with it.
// What users wrote is only ever set as text, never as HTML.
const HTML = String.raw`<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>Palm reports</title>
<style nonce="NONCE">
:root { color-scheme: dark; --soft: #a79fb5; --line: #ffffff1c; --pink: #ff4f8b; }
* { box-sizing: border-box; }
body { margin: 0; font: 15px/1.5 "Segoe UI", system-ui, sans-serif; color: #f3eef8; background: radial-gradient(90% 60% at 100% 0, #3a1330, transparent), #100c16; min-height: 100vh; }
main { max-width: 1200px; margin: 0 auto; padding: 24px; }
h1 { font-size: 24px; margin: 0 0 16px; } h2 { font-size: 19px; margin: 0; } h3 { font-size: 14px; margin: 18px 0 4px; color: var(--soft); }
input, select, textarea, button { font: inherit; color: inherit; background: #ffffff0d; border: 1px solid var(--line); border-radius: 9px; padding: 7px 11px; }
select option { background: #1b1424; }
button { cursor: pointer; } button.main { background: var(--pink); border-color: var(--pink); color: #17060d; font-weight: 600; }
:focus-visible { outline: 2px solid var(--pink); outline-offset: 2px; }
.bar { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 16px; } .bar input { flex: 1; min-width: 200px; }
.panel { background: #ffffff0a; border: 1px solid var(--line); border-radius: 14px; padding: 16px; }
.split { display: grid; grid-template-columns: minmax(300px, 420px) 1fr; gap: 16px; align-items: start; }
@media (max-width: 850px) { .split { grid-template-columns: 1fr; } }
#list { display: grid; gap: 8px; }
#list button { text-align: left; display: grid; gap: 2px; width: 100%; overflow-wrap: anywhere; } #list button[aria-current] { border-color: var(--pink); }
small, .soft { color: var(--soft); }
.text { white-space: pre-wrap; overflow-wrap: anywhere; margin: 0; }
pre { white-space: pre-wrap; overflow-wrap: anywhere; max-height: 420px; overflow: auto; background: #0006; padding: 12px; border-radius: 9px; font-size: 13px; }
textarea { width: 100%; min-height: 70px; } summary { cursor: pointer; padding: 5px 0; } [hidden] { display: none !important; }
.bad { color: #ff8f8f; }
</style>
<main>
<h1>Palm reports</h1>
<form id="login" class="bar" hidden><input id="key" type="password" autocomplete="off" aria-label="Developer key" placeholder="Developer key"><button class="main">Open</button></form>
<p id="say" class="bad" role="status"></p>
<div id="app" hidden>
<div class="bar">
<input id="q" type="search" aria-label="Search" placeholder="Search title, text, error or ID">
<select id="status" aria-label="Status"><option value="open">Open</option><option value="">All</option><option value="new">New</option><option value="investigating">Investigating</option><option value="fixing">Fix in progress</option><option value="resolved">Resolved</option><option value="fixed">Fixed</option><option value="unresolved">Unresolved</option><option value="closed">Closed</option></select>
<select id="category" aria-label="Category"><option value="">All categories</option></select>
<select id="version" aria-label="Palm version"><option value="">All versions</option></select>
<button id="out" type="button">Forget key</button>
</div>
<div class="split"><div id="list"></div><section id="one" class="panel"><p class="soft">Choose a report.</p></section></div>
</div>
</main>
<script nonce="NONCE">
"use strict";
const $ = (id) => document.getElementById(id);
const NAMES = { new: "New", investigating: "Investigating", fixing: "Fix in progress", resolved: "Resolved", fixed: "Fixed", unresolved: "Unresolved", closed: "Closed" };
const CATS = { crash: "Application crash", install: "Mod installation", download: "Download", runner: "Runner", compatibility: "Compatibility", ui: "Interface", performance: "Performance", other: "Other", idea: "Feature suggestion" };
for (const k in CATS) $("category").append(new Option(CATS[k], k));
let open = "", asked = 0;
function el(tag, text, more) { const e = document.createElement(tag); if (text) e.textContent = text; return Object.assign(e, more || {}); }
async function call(path, options) {
  const r = await fetch("/v1/" + path, Object.assign({ headers: { Authorization: "Bearer " + sessionStorage.getItem("key") } }, options));
  const v = await r.json();
  if (r.status === 401) { sessionStorage.removeItem("key"); start(); }
  if (!r.ok) throw new Error(v.error);
  return v;
}
function guard(f) { return async (e) => { $("say").textContent = ""; try { await f(e); } catch (x) { $("say").textContent = x.message; } }; }
const when = (at) => new Date(at).toLocaleString();
async function load() {
  const mine = ++asked, p = new URLSearchParams();
  for (const k of ["q", "status", "category", "version"]) if ($(k).value) p.set(k, $(k).value);
  const got = await call("reports?" + p);
  if (mine !== asked) return;
  const v = $("version").value;
  $("version").replaceChildren(new Option("All versions", ""), ...got.versions.map((x) => new Option(x, x)));
  $("version").value = v;
  $("list").replaceChildren(...got.reports.map((r) => {
    const b = el("button", "", { type: "button", onclick: guard(() => show(r.id)) });
    b.dataset.id = r.id;
    if (r.id === open) b.setAttribute("aria-current", "true");
    b.append(el("b", r.title), el("small", CATS[r.category] + " · Palm " + r.version + " · " + NAMES[r.status] + (r.reopen ? " · asks to reopen" : "") + (r.same > 1 ? " · same error " + r.same + " times" : "") + (r.unread ? " · " + r.unread + " new messages" : r.answerSeen ? " · reply read" : r.answerSeen === "" ? " · reply not read yet" : "")), el("small", r.id + " · " + when(r.at)));
    return b;
  }));
  if (!got.reports.length) $("list").append(el("p", "No reports match.", { className: "soft" }));
}
async function show(id) {
  const r = await call("reports/" + id);
  open = id;
  for (const b of $("list").querySelectorAll("button")) b.toggleAttribute("aria-current", b.dataset.id === id);
  const box = $("one");
  box.replaceChildren(el("h2", r.title), el("p", [r.id, when(r.at), CATS[r.category], "Palm " + r.version + " (" + r.build + ")", r.os, r.runner].filter(Boolean).join(" · "), { className: "soft" }));
  const part = (name, text) => text && box.append(el("h3", name), el("p", text, { className: "text" }));
  part("Description", r.description); part("Steps", r.steps); part("Expected", r.expected); part("What happened", r.actual);
  if (r.category !== "idea") part("How often", { once: "Once", sometimes: "Now and then", always: "Every time" }[r.frequency]); part("Error", r.error);
  if (r.fingerprint) box.append(el("button", "Show reports of the same error", { type: "button", onclick: guard(async () => { $("q").value = r.error.slice(0, 80); $("status").value = ""; await load(); }) }));
  box.append(el("h3", "Diagnostic files"));
  for (const name in r.files) {
    const d = el("details"); d.append(el("summary", name), el("pre", r.files[name])); box.append(d);
  }
  box.append(el("button", "Download all", { type: "button", onclick: () => {
    const a = el("a", "", { download: r.id + ".json", href: URL.createObjectURL(new Blob([JSON.stringify(r, null, 2)], { type: "application/json" })) });
    a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  } }));
  box.append(el("h3", "Conversation"));
  for (const m of r.messages) box.append(el("p", (m.dev ? "You" : m.reopen ? "User asks to reopen" : "User") + " · " + when(m.at) + (m.dev ? (m.seen ? " · read" : " · not read yet") : "") + "\n" + m.text, { className: "text" }));
  const reply = el("textarea", "", { ariaLabel: "Reply", placeholder: "Reply. The user sees it in Palm's inbox.", maxLength: 2000 });
  box.append(reply, el("button", "Reply", { type: "button", className: "main", onclick: guard(async () => {
    await call("reports/" + id + "/messages", { method: "POST", body: JSON.stringify({ text: reply.value }) });
    await load(); await show(id);
  }) }));
  const unread = r.messages.filter((m) => !m.dev && !m.seen).at(-1);
  if (unread) await call("reports/" + id + "/seen", { method: "POST", body: JSON.stringify({ upto: unread.n }) });
  box.append(el("h3", "Status"), el("p", "Resolved, Fixed, Unresolved and Closed end the conversation: the user can read it, but only write to ask for it to be reopened."));
  const set = el("select", "", { ariaLabel: "Status" });
  for (const k in NAMES) set.append(new Option(NAMES[k], k));
  set.value = r.status;
  const fix = el("input", "", { value: r.fix, placeholder: "Fixed by (commit or link)", ariaLabel: "Fixed by" });
  const fixedIn = el("input", "", { value: r.fixed_in, placeholder: "Fixed in version", ariaLabel: "Fixed in version" });
  const row = el("div", "", { className: "bar" }); row.append(set, fix, fixedIn); box.append(row);
  box.append(el("h3", "Internal notes"));
  for (const n of r.notes) box.append(el("p", when(n.at) + "\n" + n.text, { className: "text" }));
  const note = el("textarea", "", { ariaLabel: "New note", placeholder: "New note. Only you see it." });
  box.append(note, el("button", "Save", { type: "button", className: "main", onclick: guard(async () => {
    await call("reports/" + id, { method: "PATCH", body: JSON.stringify({ status: set.value, fix: fix.value, fixedIn: fixedIn.value, note: note.value }) });
    await load(); await show(id);
  }) }));
}
function start() {
  const has = !!sessionStorage.getItem("key");
  $("login").hidden = has; $("app").hidden = !has;
  if (has) guard(load)();
}
$("login").onsubmit = (e) => { e.preventDefault(); $("say").textContent = ""; sessionStorage.setItem("key", $("key").value.trim()); $("key").value = ""; start(); };
$("out").onclick = () => { sessionStorage.removeItem("key"); $("one").replaceChildren(); $("list").replaceChildren(); start(); };
let typing; $("q").oninput = () => { clearTimeout(typing); typing = setTimeout(guard(load), 250); };
for (const k of ["status", "category", "version"]) $(k).onchange = guard(load);
start();
</script>
</html>`;

export function page() {
  const nonce = crypto.randomUUID();
  return new Response(HTML.replaceAll("NONCE", nonce), {
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      "Cache-Control": "no-store",
      "Content-Security-Policy": `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'nonce-${nonce}'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
      "Referrer-Policy": "no-referrer",
      "X-Content-Type-Options": "nosniff",
      "X-Robots-Tag": "noindex",
    },
  });
}
