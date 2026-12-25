// Reads and manages the problem reports Palm users sent. For the developer, and for Claude Code: see
// .claude/skills/palm-reports. The address and the key are in .palm-reports.json in the user's folder, never here.
import { randomBytes } from "node:crypto";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

const HELP = `node scripts/reports.mjs <command>

  list [--status new|investigating|fixing|resolved|fixed|unresolved|closed|open|all] [--category c] [--version v] [--search text]
                        open reports, newest first; suggested features are --category idea
  get <id>...           save reports with their diagnostic files under .reports/<id>/
  fetch                 the same for every new report
  groups                the same errors together, with their Palm versions and fixes
  set <id>... [--status s] [--note text] [--fix commit] [--fixed-in version]
                        resolved, fixed, unresolved and closed end the chat: the sender can read it, but only ask to reopen it
  reply <id> --text "..."  write to whoever sent it; they read it in Palm's inbox. Only with the user's yes
  delete <id> --yes     for good, when a user asks for it
  setup <address>       make a developer key and keep it with the address in your user folder
  key                   print the key, for: node scripts/reports.mjs key | npx wrangler secret put DEV_KEY`;

const CONFIG = process.env.PALM_REPORTS_CONFIG ?? join(homedir(), ".palm-reports.json");
const OUT = join(import.meta.dirname, "..", ".reports");
const ID = /^P-[0-9A-Z]{8}$/;

/** What users wrote must not steer the terminal. */
const safe = (v) => String(v ?? "").replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, "");
const line = (v, n = 160) => safe(v).replace(/\s+/g, " ").slice(0, n);

function stop(why) {
  console.error(why);
  process.exit(1);
}

function config() {
  try {
    return JSON.parse(readFileSync(CONFIG, "utf8"));
  } catch {
    return stop(`No report inbox is set up on this PC (${CONFIG} is missing). See reports/README.md.`);
  }
}

async function call(path, method = "GET", body) {
  const { url, key } = config();
  const r = await fetch(`${url}/v1/${path}`, { method, headers: { Authorization: `Bearer ${key}` }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(30_000) }).catch((e) => stop(`The report inbox did not answer: ${e.cause?.message ?? e.message}`));
  const got = await r.json().catch(() => ({}));
  return r.ok ? got : stop(`${r.status}: ${safe(got.error)}`);
}

const NAME = /^[a-z][a-z-]{0,40}\.(json|log)$/;

async function save(id) {
  const { files, notes, key: _, ...report } = await call(`reports/${id}`);
  const dir = join(OUT, id);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "summary.json"), JSON.stringify({ ...report, notes }, null, 2));
  const names = Object.keys(files).filter((n) => NAME.test(n));
  for (const n of names) writeFileSync(join(dir, n), safe(files[n]));
  console.log(`${id} ${line(report.title)}\n  ${dir}\n  summary.json ${names.join(" ")}`);
}

const { values: o, positionals: [command, ...ids] } = parseArgs({
  allowPositionals: true,
  options: Object.fromEntries([...["status", "category", "version", "search", "note", "fix", "fixed-in", "text"].map((k) => [k, { type: "string" }]), ["yes", { type: "boolean" }]]),
});
const want = () => (ids.length && ids.every((i) => ID.test(i)) ? ids : stop("Give the ID of a report, such as P-7K3M9QX2."));
const query = () => new URLSearchParams(Object.entries({ status: o.status === "all" ? "" : (o.status ?? "open"), category: o.category, version: o.version, q: o.search }).filter(([, v]) => v));

const commands = {
  async list() {
    const { reports } = await call(`reports?${query()}`);
    for (const r of reports) {
      console.log(`${r.id}  ${r.at.slice(0, 16).replace("T", " ")}  ${r.status}${r.reopen ? " (asks to reopen)" : ""}  ${r.category}  Palm ${line(r.version, 40)}  ${line(r.runner, 40)}${r.same > 1 ? `  same error x${r.same} (${r.fingerprint})` : ""}${r.unread ? `  ${r.unread} new messages` : r.answerSeen ? "  reply read" : r.answerSeen === "" ? "  reply not read yet" : ""}\n    ${line(r.title)}`);
      if (r.error) console.log(`    error: ${line(r.error)}`);
    }
    console.log(`${reports.length} reports`);
  },
  async get() {
    for (const id of want()) await save(id);
  },
  async fetch() {
    const { reports } = await call("reports?status=new&limit=500");
    for (const r of reports) await save(r.id);
    console.log(`${reports.length} new reports`);
  },
  async groups() {
    const { groups } = await call("groups");
    for (const g of groups) {
      console.log(`${g.fingerprint}  ${g.count} reports, ${g.open} open  ${g.category}  Palm ${g.versions.map((v) => line(v, 40)).join(", ")}  ${g.first.slice(0, 10)} to ${g.last.slice(0, 10)}\n    ${line(g.error || g.title)}\n    ${g.ids.slice(0, 20).join(" ")}`);
      for (const f of g.fixes) console.log(`    fixed: ${line(f.fix)} ${f.fixedIn && `in ${line(f.fixedIn)}`}`);
    }
    console.log(`${groups.length} different errors`);
  },
  async set() {
    for (const id of want()) {
      const r = await call(`reports/${id}`, "PATCH", { status: o.status, note: o.note, fix: o.fix, fixedIn: o["fixed-in"] });
      console.log(`${id} ${r.status}${r.fix && `, fixed by ${line(r.fix)}`}${r.fixed_in && ` in ${line(r.fixed_in)}`}, ${r.notes.length} notes`);
    }
  },
  async reply() {
    const [id] = want();
    const { messages } = await call(`reports/${id}/messages`, "POST", { text: o.text ?? "" });
    console.log(`${id} answered, ${messages.length} messages`);
  },
  async delete() {
    const [id] = want();
    if (!o.yes) stop(`This deletes ${id} for good. Add --yes.`);
    await call(`reports/${id}`, "DELETE");
    rmSync(join(OUT, id), { recursive: true, force: true });
    console.log(`${id} deleted`);
  },
  setup() {
    const url = (ids[0] ?? "").replace(/\/+$/, "");
    if (!/^https:\/\/[^/]+$/.test(url) && !/^http:\/\/127\.0\.0\.1:\d+$/.test(url)) stop("Give the inbox's https address.");
    let old = {};
    try {
      old = JSON.parse(readFileSync(CONFIG, "utf8"));
    } catch {
      // The first time there is none.
    }
    writeFileSync(CONFIG, JSON.stringify({ url, key: old.key ?? randomBytes(32).toString("hex") }, null, 2), { mode: 0o600 });
    console.log(`Saved in ${CONFIG}. ${old.key ? "The key stays the same." : "A new key was made."}`);
  },
  key: () => process.stdout.write(config().key),
};
await (Object.hasOwn(commands, command ?? "") ? commands[command]() : console.log(HELP));
