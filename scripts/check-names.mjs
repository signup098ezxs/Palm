// Checks the Chinese mod texts and how lists name a translated mod.
// Run with: node scripts/check-names.mjs
import assert from "node:assert/strict";
import { createServer } from "vite";

globalThis.document = { documentElement: {} };
const vite = await createServer({ server: { middlewareMode: true }, appType: "custom", logLevel: "error" });
try {
  const { setLang } = await vite.ssrLoadModule("/src/i18n.ts");
  const { loadModTexts, named } = await vite.ssrLoadModule("/src/modtext.ts");
  const texts = (await vite.ssrLoadModule("/src/mods.zh.json")).default;
  for (const [summary, pair] of Object.entries(texts)) assert.ok(pair.length === 2 && pair.every((s) => s.trim()), summary);
  await loadModTexts();
  const [summary, [name]] = Object.entries(texts)[0];
  setLang("zh");
  assert.equal(named({ name: "Kerosene", summary }), `${name} (Kerosene)`);
  assert.equal(named({ name, summary }), name, "the same name is not said twice");
  assert.equal(named({ name: "New", summary: "not translated" }), "New");
  setLang("en");
  assert.equal(named({ name: "Kerosene", summary }), "Kerosene");
  console.log("check-names: all fine");
} finally {
  await vite.close();
}
