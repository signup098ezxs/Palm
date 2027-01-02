// node scripts/check-search.mjs: the search finds what people mean.
import assert from "node:assert/strict";
import { almostFinds, finds, wordsOf } from "../src/search.ts";

const has = (text, q) => finds(text, wordsOf(q));
const near = (text, q) => almostFinds(text, wordsOf(q));
assert(has("Auto Loot by Ann", "autoloot") && has("AutoLoot", "auto-loot") && has("Auto-Loot", "loot auto"));
assert(has("Café Racer", "cafe") && has("Ann's Cars", "anns cars") && has("自动拾取 Auto Loot", "自动"));
assert(!has("Share Dog", "red") && !has("Auto Loot", "auto boat"));
assert(has("anything", "  ") && has("VISE 0.9.5", "0.9.5"));
assert(near("Kerosene", "kerosine") && near("Kerosene", "keroscene") && near("Kerosene", "kersoene") && near("Auto Loot", "autolot"));
assert(!near("Kerosene", "karosine") && !near("Cars", "bars"));
console.log("check-search: all fine");
