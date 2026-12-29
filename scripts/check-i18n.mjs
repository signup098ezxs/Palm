// Checks the dictionaries against the code: every t(), tn() and en() text in src/ needs a German
// entry, every German entry needs a Chinese and a Portuguese one, and an entry must keep its
// key's {placeholders}.
// Run with `npm run check:i18n`.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const src = join(import.meta.dirname, "..", "src");
const { de, patterns } = await import(new URL("../src/de.ts", import.meta.url).href);
const { zh } = await import(new URL("../src/zh.ts", import.meta.url).href);
const { pt, patterns: ptPatterns } = await import(new URL("../src/pt.ts", import.meta.url).href);

const files = readdirSync(src, { recursive: true })
  .map(String)
  .filter((f) => /\.tsx?$/.test(f) && !/^(de|zh|pt|i18n)\.ts$/.test(f));
const str = String.raw`(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)')`;
const unquote = (s, single) => JSON.parse(`"${single ? s.replace(/\\'/g, "'").replace(/"/g, '\\"') : s}"`);
const calls = [new RegExp(String.raw`\b(?:t|en)\(\s*` + str, "g"), new RegExp(String.raw`\btn\([^,()]+,\s*` + str + String.raw`\s*,\s*` + str, "g")];
const holes = (s) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(",");

const errors = [];
const used = new Set();
for (const f of files) {
  const code = readFileSync(join(src, f), "utf8");
  for (const re of calls)
    for (const m of code.matchAll(re))
      m.slice(1).forEach((key, i) => key !== undefined && used.add(unquote(key, i % 2 === 1)));
  for (const m of code.matchAll(/\b(?:t|tn|en)\(\s*`/g))
    errors.push(`${f}: a template string in t() at offset ${m.index}. Use a plain string with {placeholders} and pass the values.`);
}
// German is complete: every text the code shows needs an entry.
for (const key of used) if (!(key in de)) errors.push(`Missing German text: ${JSON.stringify(key)}. Add it to src/de.ts.`);
// The German list also has the texts of the app's core, so Chinese is held against that.
for (const key of Object.keys(de)) if (!(key in zh)) errors.push(`Missing Chinese text: ${JSON.stringify(key)}. Add it to src/zh.ts.`);
for (const key of Object.keys(de)) if (!(key in pt)) errors.push(`Missing Portuguese text: ${JSON.stringify(key)}. Add it to src/pt.ts.`);
for (const [name, dict] of [["German", de], ["Chinese", zh], ["Portuguese", pt]])
  for (const [key, text] of Object.entries(dict))
    if (holes(key) !== holes(text)) errors.push(`Placeholders differ in ${name}: ${JSON.stringify(key)} -> ${JSON.stringify(text)}. Use the same {names} in both.`);
for (const [dict, list] of [[de, patterns], [pt, ptPatterns]])
 for (const [re, to] of list) {
  const groups = new RegExp(re.source + "|").exec("").length - 1;
  for (const m of to.matchAll(/\$(\d)/g)) if (Number(m[1]) > groups) errors.push(`Pattern ${re} uses $${m[1]} but has ${groups} groups.`);
  // tr() also sees text that is already translated, such as toasts, so a pattern must never match it.
  for (const text of Object.values(dict)) if (re.test(text)) errors.push(`Pattern ${re} matches the translated ${JSON.stringify(text)}. Anchor it more tightly.`);
}

if (errors.length) {
  console.error(errors.join("\n"));
  console.error(`check-i18n: ${errors.length} problems`);
  process.exit(1);
}
console.log(`check-i18n: ${used.size} texts, ${Object.keys(de).length} German entries, ${Object.keys(zh).length} Chinese entries, ${Object.keys(pt).length} Portuguese entries, ${patterns.length + ptPatterns.length} patterns, all fine`);
