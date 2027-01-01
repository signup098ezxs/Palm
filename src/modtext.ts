// Chinese names and summaries of mods, found by the author's own summary: when that changes, the original shows.
import { language } from "./i18n";
import type { ModInfo } from "./api";

type Said = Pick<ModInfo, "name" | "summary">;

let zh: Record<string, string[]> = {};
/** Loaded only for a Chinese Palm. */
export const loadModTexts = async () => void (zh = (await import("./mods.zh.json")).default);

/** A mod's name and summary in Palm's language where there is a translation, else as the author wrote them. */
export const said = (m: Said): Said => {
  const hit = language() === "zh" ? zh[m.summary] : undefined;
  return hit ? { name: hit[0]!, summary: hit[1]! } : m;
};

/** The name for lists: the translation with the author's own name behind it, so both can be recognised. */
export const named = (m: Said) => {
  const { name } = said(m);
  return name === m.name ? name : `${name} (${m.name})`;
};
