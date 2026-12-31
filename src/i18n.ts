// Interface languages. The English text is the key, so a missing translation shows English.
import { de, patterns as dePatterns } from "./de";
import { zh, patterns as zhPatterns } from "./zh";
import { pt, patterns as ptPatterns } from "./pt";

export type Lang = "en" | "de" | "zh" | "pt";
type Vars = Record<string, string | number>;

type Translated = Exclude<Lang, "en">;

const dicts: Record<Translated, Record<string, string>> = { de, zh, pt };
const rules: Record<Translated, [RegExp, string][]> = { de: dePatterns, zh: zhPatterns, pt: ptPatterns };
const tags: Record<Lang, string> = { en: "en", de: "de", zh: "zh-CN", pt: "pt-BR" };

/** "auto" follows Windows: German, Chinese or Portuguese for those systems, English for any other. */
export const resolve = (setting?: string): Lang => {
  if (setting === "en" || setting === "de" || setting === "zh" || setting === "pt") return setting;
  const system = navigator.language.toLowerCase();
  if (system.startsWith("de")) return "de";
  if (system.startsWith("zh")) return "zh";
  if (system.startsWith("pt")) return "pt";
  return "en";
};

let lang: Lang = resolve();

export const language = () => lang;

export const setLang = (l: Lang) => {
  lang = l;
  document.documentElement.lang = tags[l];
};

/** Dates and numbers follow the chosen language, not the system's. */
export const locale = () => {
  const system = navigator.language.toLowerCase();
  if (lang === "de") return "de-DE";
  if (lang === "zh") return system.startsWith("zh") ? navigator.language : "zh-CN";
  if (lang === "pt") return "pt-BR";
  return system.startsWith("en") ? navigator.language : "en-GB";
};

/** A page in Google Translate, in Palm's language, or in the system's when Palm shows English. */
export const translated = (url: string) => {
  const to = lang === "en" ? navigator.language : locale();
  const tl = /^zh/i.test(to) ? (/hant|tw|hk|mo/i.test(to) ? "zh-TW" : "zh-CN") : to.split("-")[0]!;
  return `https://translate.google.com/translate?${new URLSearchParams({ sl: "auto", tl, u: url })}`;
};

const fill = (s: string, vars?: Vars) => (vars ? s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m)) : s);

/** Interface text, with {placeholders}. A missing entry falls back to the English key. */
export const t = (key: string, vars?: Vars) => fill(lang === "en" ? key : (dicts[lang][key] ?? key), vars);

/** One text for one, another for any other number; German and Chinese count the same way. */
export const tn = (n: number, one: string, many: string, vars?: Vars) => t(n === 1 ? one : many, { n, ...vars });

/** Marks English text kept in a table, for the dictionary check; t() translates it where it is shown. */
export const en = (s: string) => s;

/** Text made by the app's core, such as errors and check results: a whole entry first, then a pattern. */
export const tr = (text: string | null | undefined) => {
  if (!text || lang === "en") return text ?? "";
  const table = dicts[lang];
  const hit = table[text];
  if (hit) return hit;
  for (const [re, to] of rules[lang]) {
    const m = re.exec(text);
    if (m) return to.replace(/\$(\d)/g, (_: string, i: string) => m[Number(i)] ?? "");
  }
  return text;
};
