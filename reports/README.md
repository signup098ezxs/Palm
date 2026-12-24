# Palm's report inbox

Where "Report a problem" and "Suggest a feature" in Palm send what users write: a Cloudflare Worker (`worker.js`) with a D1 database
(`schema.sql`). Both fit Cloudflare's free plan, which needs no payment card.

- Anyone can send a report (`POST /v1/reports`). Palm is open source, so a key inside it would protect nothing.
  Instead there are limits: size, fields, 5 reports a minute from one address, 300 a day in all.
- Reading, changing and deleting needs the developer key. It exists as a secret of the Worker and in
  `.palm-reports.json` in the developer's user folder, never in this repository or in Palm.
- The sender and the developer can write to each other about a report. Palm makes a random key for every report and
  keeps it on the user's PC. That key opens the messages of this one report, and nothing else in it.
  A copy of Palm's data folder holds the keys too.
- The Worker does not store who sent a report. Palm removes passwords, keys, cookies, email addresses and user names
  it recognises before the user looks through the report, and once more before sending.

## Set it up once

This is done for Palm: the inbox runs at `https://palm-reports.palm-mods.workers.dev`. After a change to `worker.js` or
`dashboard.js`, only step 4 is needed; after one to `schema.sql`, step 3 first. It adds what is missing and keeps the rest. The steps are for a fork, or a new account.

You need a free Cloudflare account. In this folder (`reports`):

1. `npx wrangler login` opens the browser and asks you to allow it.
2. `npx wrangler d1 create palm-reports` prints a `database_id`. Put it into `wrangler.toml`.
3. `npx wrangler d1 execute palm-reports --remote --file schema.sql` makes the tables.
4. `npx wrangler deploy` puts the Worker online and prints its address, `https://palm-reports.<name>.workers.dev`.
   A new account first chooses `<name>` under Workers in Cloudflare's dashboard. It is public, so use no real name.
5. `node ../scripts/reports.mjs setup <that address>` makes your developer key.
6. `node ../scripts/reports.mjs key | npx wrangler secret put DEV_KEY` gives the Worker the same key.
   Until then it refuses to show anything.
7. Put the address into `INBOX` in `src-tauri/src/report.rs`. The next version of Palm can then send reports.

To check it: `node ../scripts/reports.mjs list` says `0 reports`.

On another PC, copy `.palm-reports.json` there. To change the key, delete that file and repeat steps 5 and 6.

## Use it

- Claude Code: "Check for new Palm reports, investigate the latest problems, and fix anything you can reproduce."
  It follows `.claude/skills/palm-reports`.
- Suggested features: `node scripts/reports.mjs list --category idea`, or the category on the Worker's page.
- By hand: `node scripts/reports.mjs`, or open the Worker's address and enter the key (`node scripts/reports.mjs key`).
- Answer someone: `node scripts/reports.mjs reply <id> --text "..."`, or Reply on the Worker's page. They read it in
  Palm's Inbox, from the version that has one. `list` says whether they have read it.
- Someone wants their report gone: `node scripts/reports.mjs delete <id> --yes`.

## Try it on this PC

`npm run test:reports` runs the tests. For the whole way from Palm:

1. `PALM_REPORTS_KEY=<any 32 letters> node reports/local.mjs 8787`
2. Start a debug build of Palm with `PALM_REPORTS_URL=http://127.0.0.1:8787`. Release builds ignore this.
