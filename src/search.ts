/** Small letters without accents; anything but letters and digits is a space. "Café-Loot" is "cafe loot". */
const plain = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/['’]/g, "").replace(/[^\p{L}\p{N}]+/gu, " ").trim();

export const wordsOf = (q: string) => plain(q).split(" ").filter(Boolean);

/** Every word is in the text, in any order. A longer one also counts across a space: "autoloot" finds "Auto Loot". */
export function finds(text: string, words: string[]) {
  if (!words.length) return true;
  const spaced = plain(text);
  const joined = spaced.replaceAll(" ", "");
  return words.every((w) => spaced.includes(w) || (w.length >= 5 && joined.includes(w)));
}

/** One letter too many, missing, wrong, or two swapped. */
function near(a: string, b: string) {
  if (Math.abs(a.length - b.length) > 1) return false;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  const rest = (x: string, n: number) => x.slice(i + n);
  return rest(a, 1) === rest(b, 1) || rest(a, 1) === rest(b, 0) || rest(a, 0) === rest(b, 1) || (a[i] === b[i + 1] && a[i + 1] === b[i] && rest(a, 2) === rest(b, 2));
}

/** For when nothing fits: the same, with one typing mistake in each longer word. Give it names, not whole texts. */
export function almostFinds(text: string, words: string[]) {
  const all = plain(text).split(" ");
  // "autolot" is near "auto loot" too.
  const units = [...all, ...all.slice(1).map((w, i) => all[i] + w)];
  return words.every((w) => finds(text, [w]) || (w.length >= 5 && units.some((u) => near(w, u))));
}
