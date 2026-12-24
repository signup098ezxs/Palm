// The report inbox on this PC, with Node's own SQLite in place of D1: for the tests, and for trying Palm
// against it. `node reports/local.mjs [port] [database file]`, with the key in PALM_REPORTS_KEY.
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { pathToFileURL } from "node:url";
import worker from "./worker.js";

/** The part of D1 the worker uses. */
export function d1(file = ":memory:") {
  const db = new DatabaseSync(file);
  db.exec(readFileSync(new URL("schema.sql", import.meta.url), "utf8"));
  const prepare = (sql, values = []) => ({
    bind: (...v) => prepare(sql, v.map((x) => (x instanceof ArrayBuffer ? new Uint8Array(x) : x))),
    all: async () => ({ results: db.prepare(sql).all(...values) }),
    first: async () => db.prepare(sql).get(...values) ?? null,
    run: async () => ({ meta: { changes: Number(db.prepare(sql).run(...values).changes) } }),
  });
  return {
    prepare,
    batch: async (all) => {
      db.exec("BEGIN");
      try {
        const done = [];
        for (const s of all) done.push(await s.run());
        db.exec("COMMIT");
        return done;
      } catch (e) {
        db.exec("ROLLBACK");
        throw e;
      }
    },
  };
}

export function serve(env, port = 0) {
  const server = createServer(async (req, res) => {
    const parts = [];
    for await (const p of req) parts.push(p);
    const r = await worker.fetch(new Request(`http://${req.headers.host}${req.url}`, { method: req.method, headers: req.headers, body: parts.length ? Buffer.concat(parts) : undefined }), env);
    res.writeHead(r.status, Object.fromEntries(r.headers));
    res.end(Buffer.from(await r.arrayBuffer()));
  });
  return new Promise((ok) => server.listen(port, "127.0.0.1", () => ok(server)));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const server = await serve({ DB: d1(process.argv[3]), DEV_KEY: process.env.PALM_REPORTS_KEY }, Number(process.argv[2]) || 8787);
  console.log(`Report inbox at http://127.0.0.1:${server.address().port}`);
}
