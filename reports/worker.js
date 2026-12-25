// Palm's report inbox, a Cloudflare Worker with a D1 database. Anyone may send a report, because Palm
// is open source and a key inside it would be no secret. Whoever sent one can read and answer the messages about it
// with the key Palm made for that report. Everything else needs the developer's key.
import { page } from "./dashboard.js";

const CATEGORIES = ["crash", "install", "download", "runner", "compatibility", "ui", "performance", "other", "idea"];
const FREQUENCIES = ["once", "sometimes", "always"];
const GOING = ["new", "investigating", "fixing"];
/** Any other status closes a report: its sender can read it, but only write to ask for it to be opened again. */
const STATUSES = [...GOING, "resolved", "fixed", "unresolved", "closed"];
const OPEN = `(${GOING.map((s) => `'${s}'`).join(", ")})`;
/** The longest text of each field. */
const TEXTS = { title: 140, description: 4000, steps: 4000, expected: 2000, actual: 2000, version: 40, build: 40, os: 120, runner: 120, error: 4000 };
/** The longest body; a D1 row holds 2 MB. */
const MOST = 1_500_000;
const FILES = 12;
/** Reports a day from everyone together, so a flood cannot fill the database. */
const DAILY = 300;
/** The longest message, and the most about one report. */
const MESSAGE = 2000;
const MESSAGES = 200;
/** The most reports one Palm asks about; it keeps 50. */
const CHATS = 50;
/** A report's messages from its sender that the developer has not opened. */
const UNREAD = "(SELECT COUNT(*) FROM messages m WHERE m.id = r.id AND m.dev = 0 AND m.seen = '')";

/** Its sender asked to open it again, and the developer has not answered that yet. */
const REOPEN = "EXISTS (SELECT 1 FROM reopens o WHERE o.id = r.id AND o.done = 0)";

const FACTS = "id, at, title, category, frequency, version, build, os, runner, error, fingerprint, status, fix, fixed_in, size";

class Refused extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

const json = (value, status = 200) =>
  new Response(JSON.stringify(value), { status, headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" } });

async function squeeze(bytes, stream) {
  return new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(stream)).arrayBuffer());
}

/** The body as text, given up on as soon as it is too long, whatever its header says. */
async function read(request) {
  if (!request.body) throw new Refused(400, "Empty");
  const parts = [];
  let size = 0;
  for await (const part of request.body) {
    size += part.length;
    if (size > MOST) throw new Refused(413, "The report is too large");
    parts.push(part);
  }
  return new Blob(parts).text();
}

async function body(request) {
  try {
    const value = JSON.parse(await read(request));
    if (value && typeof value === "object" && !Array.isArray(value)) return value;
  } catch (e) {
    if (e instanceof Refused) throw e;
  }
  throw new Refused(400, "Not a JSON object");
}

/** Text without the control characters that could steer a terminal. */
const plain = (v, most) => (typeof v === "string" ? v : "").replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, "").trim().slice(0, most);

async function submit(request, env) {
  const from = request.headers.get("CF-Connecting-IP") ?? "";
  if (env.LIMIT && !(await env.LIMIT.limit({ key: from })).success) throw new Refused(429, "Too many reports. Try again in a minute.");
  const r = await body(request);
  if (!/^[0-9a-f-]{32,36}$/.test(r.key ?? "")) throw new Refused(400, "key is missing");
  const known = await env.DB.prepare("SELECT id FROM reports WHERE key = ?").bind(r.key).first();
  if (known) return json({ id: known.id });
  const text = Object.fromEntries(Object.entries(TEXTS).map(([k, most]) => [k, plain(r[k], most)]));
  if (!text.title) throw new Refused(400, "title is missing");
  if (!CATEGORIES.includes(r.category)) throw new Refused(400, "Unknown category");
  if (!FREQUENCIES.includes(r.frequency)) throw new Refused(400, "Unknown frequency");
  const fingerprint = /^[0-9a-f]{16}$/.test(r.fingerprint ?? "") ? r.fingerprint : "";
  const files = Object.entries(r.files ?? {});
  if (files.length > FILES || !files.every(([name, v]) => /^[a-z][a-z-]{0,40}\.(json|log)$/.test(name) && typeof v === "string")) throw new Refused(400, "Unknown files");
  const at = new Date().toISOString();
  const { n } = await env.DB.prepare("SELECT COUNT(*) AS n FROM reports WHERE at >= ?").bind(new Date(Date.now() - 86_400_000).toISOString()).first();
  if (n >= DAILY) throw new Refused(429, "The inbox is full for today. Try again tomorrow.");
  const packed = await squeeze(JSON.stringify(Object.fromEntries(files)), new CompressionStream("gzip"));
  // Letters and digits that are not mixed up when read out.
  const id = "P-" + [...crypto.getRandomValues(new Uint8Array(8))].map((b) => "23456789ABCDEFGHJKLMNPQRSTUVWXYZ"[b % 32]).join("");
  const row = { id, key: r.key, at, category: r.category, frequency: r.frequency, fingerprint, size: packed.length, ...text };
  const names = Object.keys(row);
  // Both or neither. The same report sent twice at once hits the unique key.
  try {
    await env.DB.batch([
      env.DB.prepare(`INSERT INTO reports (${names.join(", ")}) VALUES (${names.map(() => "?").join(", ")})`).bind(...Object.values(row)),
      env.DB.prepare("INSERT INTO bundles (id, files) VALUES (?, ?)").bind(id, packed.buffer),
    ]);
  } catch (e) {
    const twin = await env.DB.prepare("SELECT id FROM reports WHERE key = ?").bind(r.key).first();
    if (!twin) throw e;
    return json({ id: twin.id });
  }
  return json({ id }, 201);
}

/** The developer's key, compared through its hash so the time taken says nothing about it. */
async function allowed(request, env) {
  const want = env.DEV_KEY ?? "";
  const got = /^Bearer (.+)$/.exec(request.headers.get("Authorization") ?? "")?.[1] ?? "";
  if (want.length < 32 || !got) return false;
  const hash = async (t) => new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(t)));
  const [a, b] = [await hash(want), await hash(got)];
  return a.reduce((diff, x, i) => diff | (x ^ b[i]), 0) === 0;
}

async function list(url, env) {
  const q = url.searchParams;
  const [where, values] = [[], []];
  for (const k of ["category", "version", "fingerprint"]) {
    if (!q.get(k)) continue;
    where.push(`${k} = ?`);
    values.push(q.get(k));
  }
  if (q.get("status") === "open") where.push(`(status IN ${OPEN} OR ${UNREAD} > 0 OR ${REOPEN})`);
  else if (q.get("status")) {
    where.push("status = ?");
    values.push(q.get("status"));
  }
  if (q.get("q")) {
    where.push("(" + ["id", "title", "description", "error", "runner"].map((k) => `instr(lower(${k}), ?) > 0`).join(" OR ") + ")");
    values.push(...Array(5).fill(q.get("q").toLowerCase()));
  }
  const most = Math.min(Math.max(Number(q.get("limit")) || 100, 1), 500);
  const twins = "(SELECT COUNT(*) FROM reports t WHERE t.fingerprint = r.fingerprint AND r.fingerprint <> '') AS same";
  const answered = "(SELECT seen FROM messages m WHERE m.id = r.id AND m.dev = 1 ORDER BY n DESC LIMIT 1) AS answerSeen";
  const sql = `SELECT ${FACTS}, ${twins}, ${UNREAD} AS unread, ${REOPEN} AS reopen, ${answered} FROM reports r ${where.length ? "WHERE " + where.join(" AND ") : ""} ORDER BY at DESC LIMIT ${most}`;
  const { results } = await env.DB.prepare(sql).bind(...values).all();
  const versions = await env.DB.prepare("SELECT DISTINCT version FROM reports ORDER BY version DESC").all();
  return json({ reports: results, versions: versions.results.map((v) => v.version) });
}

/** Reports of the same error together: how many, in which Palm versions, and what fixed it. */
async function groups(env) {
  const { results } = await env.DB.prepare(`SELECT ${FACTS} FROM reports WHERE fingerprint <> '' ORDER BY at DESC LIMIT 5000`).all();
  const all = new Map();
  for (const r of results) {
    if (!all.has(r.fingerprint)) all.set(r.fingerprint, { fingerprint: r.fingerprint, title: r.title, error: r.error, category: r.category, count: 0, open: 0, first: r.at, last: r.at, versions: [], ids: [], fixes: [] });
    const g = all.get(r.fingerprint);
    g.count++;
    if (GOING.includes(r.status)) g.open++;
    g.first = r.at;
    if (!g.versions.includes(r.version)) g.versions.push(r.version);
    g.ids.push(r.id);
    if ((r.fix || r.fixed_in) && !g.fixes.some((f) => f.fix === r.fix && f.fixedIn === r.fixed_in)) g.fixes.push({ fix: r.fix, fixedIn: r.fixed_in });
  }
  return json({ groups: [...all.values()].sort((a, b) => b.open - a.open || b.count - a.count) });
}

async function one(id, env) {
  const report = await env.DB.prepare("SELECT * FROM reports WHERE id = ?").bind(id).first();
  if (!report) throw new Refused(404, "There is no such report");
  const bundle = await env.DB.prepare("SELECT files FROM bundles WHERE id = ?").bind(id).first();
  const notes = await env.DB.prepare("SELECT at, text FROM notes WHERE id = ? ORDER BY at").bind(id).all();
  const files = bundle ? JSON.parse(new TextDecoder().decode(await squeeze(new Uint8Array(bundle.files), new DecompressionStream("gzip")))) : {};
  return json({ ...report, files, notes: notes.results, messages: await messages(id, env) });
}

async function messages(id, env) {
  return (await env.DB.prepare("SELECT m.n, m.at, m.dev, m.text, m.seen, o.n IS NOT NULL AS reopen FROM messages m LEFT JOIN reopens o ON o.n = m.n WHERE m.id = ? ORDER BY m.n").bind(id).all()).results;
}

/** Everything the other side wrote up to message `upto` was opened. */
const seen = (id, dev, upto, env) => env.DB.prepare("UPDATE messages SET seen = ? WHERE id = ? AND dev = ? AND seen = '' AND n <= ?").bind(new Date().toISOString(), id, dev ? 0 : 1, upto);

/** The developer decided about a request to open the report again. */
const decided = (id, env) => env.DB.prepare("UPDATE reopens SET done = 1 WHERE id = ? AND done = 0").bind(id);

/** One more message. Whoever writes has read what came before. `reopen`: it asks to open the closed report again. */
async function write(id, dev, value, env, reopen = false) {
  const text = plain(value, MESSAGE);
  if (!text) throw new Refused(400, "The message is empty");
  const all = await messages(id, env);
  const last = all.at(-1);
  // Sent again after a lost answer.
  if (!reopen && last && !!last.dev === dev && last.text === text) return;
  if (all.length >= MESSAGES) throw new Refused(409, "There are too many messages about this report");
  const steps = [seen(id, dev, last?.n ?? 0, env), env.DB.prepare("INSERT INTO messages (id, at, dev, text) VALUES (?, ?, ?, ?)").bind(id, new Date().toISOString(), dev ? 1 : 0, text)];
  if (reopen) steps.push(env.DB.prepare("INSERT INTO reopens (n, id) SELECT MAX(n), id FROM messages WHERE id = ?").bind(id));
  if (dev) steps.push(decided(id, env));
  await env.DB.batch(steps);
}

/** What a sender may see of their own reports: how each one stands, and its messages. */
async function chats(keys, env) {
  if (!Array.isArray(keys) || keys.length > CHATS || !keys.every((k) => typeof k === "string")) throw new Refused(400, "keys is no list of keys");
  if (!keys.length) return json({ chats: [] });
  const marks = keys.map(() => "?").join(", ");
  const { results } = await env.DB.prepare(`SELECT r.id, r.key, r.status, r.fixed_in AS fixedIn, ${REOPEN} AS reopen FROM reports r WHERE r.key IN (${marks})`).bind(...keys).all();
  const { results: all } = await env.DB.prepare(`SELECT m.id, m.n, m.at, m.dev, m.text, m.seen, o.n IS NOT NULL AS reopen FROM messages m JOIN reports r ON r.id = m.id LEFT JOIN reopens o ON o.n = m.n WHERE r.key IN (${marks}) ORDER BY m.n`).bind(...keys).all();
  return json({ chats: results.map((r) => ({ ...r, reopen: !!r.reopen, messages: all.filter((m) => m.id === r.id).map(({ id: _, ...m }) => ({ ...m, dev: !!m.dev, reopen: !!m.reopen })) })) });
}

/** The sender's side. The report's key is in the body, so it is in no address and no log. */
async function chat(what, request, env) {
  const b = await body(request);
  if (!what) return chats(b.keys, env);
  const own = await env.DB.prepare(`SELECT id, status, ${REOPEN} AS reopen FROM reports r WHERE key = ?`).bind(typeof b.key === "string" ? b.key : "").first();
  if (!own) throw new Refused(404, "There is no such report");
  if (what === "seen") await seen(own.id, false, Number(b.upto) || 0, env).run();
  else {
    if (env.LIMIT && !(await env.LIMIT.limit({ key: request.headers.get("CF-Connecting-IP") ?? "" })).success) throw new Refused(429, "Too many messages. Try again in a minute.");
    const reopen = what === "reopen";
    if (reopen === GOING.includes(own.status)) throw new Refused(409, reopen ? "This report is open" : "This report is closed");
    // One request at a time; the same one also comes again after a lost answer.
    if (!own.reopen) await write(own.id, false, b.text, env, reopen);
  }
  return chats([b.key], env);
}

/** The developer's side. */
async function answerReport(id, what, request, env) {
  const b = await body(request);
  if (!(await env.DB.prepare("SELECT id FROM reports WHERE id = ?").bind(id).first())) throw new Refused(404, "There is no such report");
  if (what === "seen") await seen(id, true, Number(b.upto) || 0, env).run();
  else await write(id, true, b.text, env);
  return json({ id, messages: await messages(id, env) });
}

async function change(id, request, env) {
  const c = await body(request);
  const known = await env.DB.prepare("SELECT status FROM reports WHERE id = ?").bind(id).first();
  if (!known) throw new Refused(404, "There is no such report");
  if (c.status !== undefined && !STATUSES.includes(c.status)) throw new Refused(400, `status is one of ${STATUSES.join(", ")}`);
  const steps = [];
  for (const [k, column] of [["status", "status"], ["fix", "fix"], ["fixedIn", "fixed_in"]])
    if (typeof c[k] === "string") steps.push(env.DB.prepare(`UPDATE reports SET ${column} = ? WHERE id = ?`).bind(plain(c[k], 300), id));
  if (plain(c.note, 4000)) steps.push(env.DB.prepare("INSERT INTO notes (id, at, text) VALUES (?, ?, ?)").bind(id, new Date().toISOString(), plain(c.note, 4000)));
  if (!steps.length) throw new Refused(400, "Nothing to change");
  if (c.status !== undefined && c.status !== known.status) steps.push(decided(id, env));
  await env.DB.batch(steps);
  return one(id, env);
}

async function remove(id, env) {
  const [gone] = await env.DB.batch(["reports", "bundles", "notes", "messages", "reopens"].map((t) => env.DB.prepare(`DELETE FROM ${t} WHERE id = ?`).bind(id)));
  if (!gone.meta.changes) throw new Refused(404, "There is no such report");
  return json({ deleted: id });
}

async function answer(request, env) {
  const url = new URL(request.url);
  const [method, path] = [request.method, url.pathname];
  if (path === "/" && method === "GET") return page();
  if (path === "/v1/reports" && method === "POST") return submit(request, env);
  const mine = /^\/v1\/chats(?:\/(seen|send|reopen))?$/.exec(path);
  if (mine && method === "POST") return chat(mine[1], request, env);
  if (!path.startsWith("/v1/")) throw new Refused(404, "Nothing here");
  if (!(await allowed(request, env))) throw new Refused(401, "The developer key is missing or wrong");
  if (path === "/v1/reports" && method === "GET") return list(url, env);
  if (path === "/v1/groups" && method === "GET") return groups(env);
  const id = /^\/v1\/reports\/(P-[0-9A-Z]{8})$/.exec(path)?.[1];
  const about = /^\/v1\/reports\/(P-[0-9A-Z]{8})\/(messages|seen)$/.exec(path);
  if (about && method === "POST") return answerReport(about[1], about[2], request, env);
  if (id && method === "GET") return one(id, env);
  if (id && method === "PATCH") return change(id, request, env);
  if (id && method === "DELETE") return remove(id, env);
  throw new Refused(404, "Nothing here");
}

export default {
  async fetch(request, env) {
    try {
      return await answer(request, env);
    } catch (e) {
      if (e instanceof Refused) return json({ error: e.message }, e.status);
      console.error(e);
      return json({ error: "The report inbox had a problem" }, 500);
    }
  },
};
