// The report inbox and the command that reads it, together. Run with `npm run test:reports`.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { d1, serve } from "./local.mjs";

const KEY = "k".repeat(64);
const dir = mkdtempSync(join(tmpdir(), "palm-reports-"));
const env = { DB: d1(join(dir, "db")), DEV_KEY: KEY };
const server = await serve(env);
const url = `http://127.0.0.1:${server.address().port}`;
const call = async (path, method = "GET", body, key = KEY) => {
  const r = await fetch(`${url}/${path}`, { method, headers: key ? { Authorization: `Bearer ${key}` } : {}, body: typeof body === "string" ? body : body && JSON.stringify(body) });
  return [r.status, await r.json()];
};
const report = (n, more) => ({ key: String(n).padStart(32, "0"), title: "It broke", category: "install", description: "", steps: "", expected: "", actual: "", frequency: "once", version: "0.9.10", build: "abc", os: "Windows 11", runner: "Vodka 0.9.0", error: "boom", fingerprint: "00000000000000aa", files: { "application.log": "line one\nüñ 中文" }, ...more });
const send = (r, key = null) => call("v1/reports", "POST", r, key);

try {
  // Sending needs no key, and a report sent again after a lost answer is not stored twice.
  const [made, { id }] = await send(report(1));
  assert.equal(made, 201);
  assert.match(id, /^P-[0-9A-Z]{8}$/);
  assert.deepEqual(await send(report(1)), [200, { id }]);
  const both = await Promise.all([send(report(2, { version: "0.9.9", title: "Again\u001b[31m" })), send(report(2, { version: "0.9.9" }))]);
  assert.equal(both[0][1].id, both[1][1].id);

  // A suggested feature comes the same way and is found by its category.
  const [idea, { id: wish }] = await send(report(5, { title: "A dark map", category: "idea", error: "", fingerprint: "", files: {} }));
  assert.equal(idea, 201);
  assert.deepEqual((await call("v1/reports?category=idea"))[1].reports.map((r) => r.id), [wish]);
  await call(`v1/reports/${wish}`, "DELETE");

  // What is not a report is refused.
  for (const bad of [report(3, { title: " " }), report(3, { category: "x" }), report(3, { frequency: 1 }), report(3, { key: "../x" }), report(3, { files: { "../x.log": "" } }), report(3, { files: { "a.exe": "" } }), report(3, { files: { "a.log": 1 } }), "no json", "[]"])
    assert.equal((await send(bad))[0], 400, JSON.stringify(bad));
  assert.equal((await send(report(3, { files: { "a.log": "x".repeat(1_600_000) } })))[0], 413);

  // Everything but sending needs the right key, and nothing opens while none is set.
  for (const [path, method] of [["v1/reports"], [`v1/reports/${id}`], [`v1/reports/${id}`, "PATCH"], [`v1/reports/${id}`, "DELETE"], ["v1/groups"]])
    for (const key of [null, "wrong", KEY + "k"]) assert.equal((await call(path, method, method === "PATCH" ? {} : undefined, key))[0], 401);
  env.DEV_KEY = undefined;
  assert.equal((await call("v1/reports", "GET", undefined, "undefined"))[0], 401);
  env.DEV_KEY = KEY;

  // Read back, with files as they were sent and without control characters in the fields.
  const [, one] = await call(`v1/reports/${id}`);
  assert.equal(one.files["application.log"], "line one\nüñ 中文");
  assert.equal(one.status, "new");
  const ids = async (q) => (await call(`v1/reports?${q}`))[1].reports.map((r) => r.title);
  assert.deepEqual(await ids("version=0.9.9"), ["Again[31m"]);
  assert.equal((await ids("q=BOOM&category=install&status=open")).length, 2);
  assert.equal((await ids("q=%25")).length, 0, "a search is no pattern");
  assert.equal((await ids("category=ui")).length, 0);

  // Status, fix and notes.
  assert.equal((await call(`v1/reports/${id}`, "PATCH", { status: "nope" }))[0], 400);
  assert.equal((await call("v1/reports/P-22222222", "PATCH", { status: "new" }))[0], 404);

  // The developer and the sender write to each other, and each sees whether the other has read it.
  const mine = String(1).padStart(32, "0");
  const about = async (what, more) => call(`v1/chats${what}`, "POST", more, null);
  const chat = async () => (await about("", { keys: [mine, "f".repeat(32)] }))[1].chats;
  const row = async () => (await call("v1/reports"))[1].reports.find((r) => r.id === id);
  assert.deepEqual(await chat(), [{ id, key: mine, status: "new", fixedIn: "", reopen: false, messages: [] }]);
  assert.equal((await row()).answerSeen, null);
  assert.equal((await call(`v1/reports/${id}/messages`, "POST", { text: "Try\u001b this\nplease" }))[0], 200);
  await call(`v1/reports/${id}/messages`, "POST", { text: "Try\u001b this\nplease" });
  let [{ messages }] = await chat();
  assert.deepEqual(messages.map((m) => [m.dev, m.text, m.seen]), [[true, "Try this\nplease", ""]], "sent twice, kept once");
  assert.equal((await row()).answerSeen, "");
  await about("/seen", { key: mine, upto: messages[0].n - 1 });
  assert.equal((await row()).answerSeen, "", "only what was shown counts as read");
  await about("/seen", { key: mine, upto: messages[0].n });
  assert.match((await row()).answerSeen, /^20/);
  for (const status of ["resolved", "fixed", "unresolved", "closed"]) {
    await call(`v1/reports/${id}`, "PATCH", { status });
    assert.equal((await about("/send", { key: mine, text: "It works" }))[0], 409, `${status} ends the conversation`);
    assert.deepEqual([(await chat())[0].status, (await chat())[0].messages.length], [status, 1], "still there to read");
    assert.ok(!(await call("v1/reports?status=open"))[1].reports.some((r) => r.id === id));
  }
  await call(`v1/reports/${id}`, "PATCH", { status: "investigating" });
  [, { chats: [{ messages }] }] = await about("/send", { key: mine, text: "It works" });
  await call(`v1/reports/${id}`, "PATCH", { status: "closed" });
  assert.deepEqual(messages.map((m) => [m.dev, m.text]), [[true, "Try this\nplease"], [false, "It works"]]);
  assert.equal((await row()).unread, 1);
  assert.ok((await call("v1/reports?status=open"))[1].reports.some((r) => r.id === id), "a message not read yet keeps a closed report up");
  await call(`v1/reports/${id}/seen`, "POST", { upto: messages[1].n });
  assert.equal((await row()).unread, 0);
  assert.match((await chat())[0].messages[1].seen, /^20/);

  // The sender of a closed report asks to open it again, with a reason, once until the developer decides.
  const ask = (text) => about("/reopen", { key: mine, text });
  const listed = async () => (await call("v1/reports?status=open"))[1].reports.some((r) => r.id === id);
  assert.equal((await ask(" "))[0], 400, "not without a reason");
  assert.equal(await listed(), false);
  // The same words as the last message still count as a request.
  const [asked, { chats: [wants] }] = await ask("It works");
  assert.deepEqual([asked, wants.status, wants.reopen, wants.messages.map((m) => m.reopen)], [200, "closed", true, [false, false, true]]);
  assert.equal((await ask("It works"))[1].chats[0].messages.length, 3, "one request at a time");
  assert.equal((await about("/send", { key: mine, text: "x" }))[0], 409, "still closed");
  await call(`v1/reports/${id}/seen`, "POST", { upto: wants.messages[2].n });
  assert.deepEqual([(await row()).unread, (await row()).reopen, await listed()], [0, 1, true], "read, but not decided");
  assert.equal((await call(`v1/reports/${id}`))[1].messages[2].reopen, 1);
  await call(`v1/reports/${id}`, "PATCH", { status: "closed", note: "thinking" });
  assert.equal((await chat())[0].reopen, true, "a note decides nothing");
  await call(`v1/reports/${id}/messages`, "POST", { text: "It stays closed" });
  assert.deepEqual([(await chat())[0].reopen, await listed()], [false, false], "an answer without opening it is a no");
  assert.equal((await ask("Look again"))[1].chats[0].reopen, true);
  await call(`v1/reports/${id}`, "PATCH", { status: "investigating" });
  assert.deepEqual([(await chat())[0].reopen, (await chat())[0].messages.at(-1).reopen], [false, true]);
  assert.equal((await ask("Again"))[0], 409, "it is open");
  await call(`v1/reports/${id}`, "PATCH", { status: "new" });
  // Nobody writes or reads without the key of that report, or the developer's.
  for (const what of ["/send", "/seen", "/reopen"]) for (const key of ["f".repeat(32), "", null, id]) assert.equal((await about(what, { key, text: "x", upto: 9 }))[0], 404);
  for (const what of ["messages", "seen"]) assert.equal((await call(`v1/reports/${id}/${what}`, "POST", { text: "x" }, mine))[0], 401);
  assert.deepEqual((await about("", { keys: [id, ""] }))[1].chats, []);
  assert.equal((await about("", { keys: Array(51).fill("x") }))[0], 400);
  assert.equal((await about("/send", { key: mine, text: "  " }))[0], 400);
  env.LIMIT = { limit: async () => ({ success: false }) };
  assert.equal((await about("/send", { key: mine, text: "again" }))[0], 429);
  delete env.LIMIT;

  // The same through the command Claude Code uses.
  const config = join(dir, "config.json");
  writeFileSync(config, JSON.stringify({ url, key: KEY }));
  const script = join(import.meta.dirname, "..", "scripts", "reports.mjs");
  const run = async (...args) => (await promisify(execFile)(process.execPath, [script, ...args], { env: { ...process.env, PALM_REPORTS_CONFIG: config } })).stdout;
  assert.match(await run("list"), /same error x2[\s\S]*2 reports/);
  const kept = join(import.meta.dirname, "..", ".reports", id);
  try {
    await run("get", id);
    assert.equal(readFileSync(join(kept, "application.log"), "utf8"), "line one\nüñ 中文");
    assert.equal(JSON.parse(readFileSync(join(kept, "summary.json"), "utf8")).title, "It broke");
    assert.match(await run("set", id, "--status", "resolved", "--fix", "abc123", "--fixed-in", "1.0.0", "--note", "a note"), /resolved, fixed by abc123 in 1\.0\.0, 2 notes/);
    assert.match(await run("reply", id, "--text", "Fixed"), /answered, 6 messages/);
    assert.match(await run("list", "--status", "all"), /reply not read yet/);
    assert.match(await run("groups"), /2 reports, 1 open {2}install {2}Palm (0\.9\.10, 0\.9\.9|0\.9\.9, 0\.9\.10)[\s\S]*fixed: abc123 in 1\.0\.0/);
    assert.doesNotMatch(await run("list"), new RegExp(id));
    await assert.rejects(run("delete", id), /--yes/);
    await run("delete", id, "--yes");
    assert.equal(existsSync(kept), false);
  } finally {
    rmSync(kept, { recursive: true, force: true });
  }
  assert.equal((await call(`v1/reports/${id}`))[0], 404);
  assert.equal((await env.DB.prepare("SELECT (SELECT COUNT(*) FROM messages) + (SELECT COUNT(*) FROM reopens) AS n").first()).n, 0, "a deleted report takes its messages along");
  writeFileSync(config, JSON.stringify({ url, key: "wrong" }));
  await assert.rejects(run("list"), /401/);

  // A flood is stopped, by address and for everyone together.
  env.LIMIT = { limit: async () => ({ success: false }) };
  assert.equal((await send(report(4)))[0], 429);
  delete env.LIMIT;
  const codes = [];
  for (let n = 10; n < 312; n++) codes.push((await send(report(n)))[0]);
  assert.deepEqual([codes[0], codes.at(-1)], [201, 429]);

  // The page holds no data and runs no script but its own.
  const page = await fetch(url);
  assert.match(page.headers.get("Content-Security-Policy"), /default-src 'none'; script-src 'nonce-/);
  assert.doesNotMatch(await page.text(), /NONCE|It broke/);
  console.log("reports: all fine");
} finally {
  server.close();
  server.closeAllConnections();
}
