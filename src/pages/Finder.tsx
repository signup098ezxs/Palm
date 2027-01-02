import { useEffect, useRef, useState } from "react";
import { Search } from "lucide-react";
import { CATEGORIES } from "../api";
import { Modal, useStore } from "../ui";
import { byFeatured } from "./Discover";
import { SETTINGS } from "./Settings";
import { t } from "../i18n";
import { finds, wordsOf } from "../search";

type Hit = { name: string; kind: string; go: () => void };

/** Ctrl+K: jump to a mod, a page or a setting from anywhere. */
export function Finder({ onClose }: { onClose: () => void }) {
  const s = useStore();
  const [q, setQ] = useState("");
  const [at, setAt] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => void list.current?.children[at]?.scrollIntoView({ block: "nearest" }), [at]);

  const mods = s.catalogue?.mods ?? [];
  const here = new Set(s.installed.map((i) => i.record.info.uid));
  const all: Hit[] = [
    { name: t("Home"), kind: t("Page"), go: () => s.go("home") },
    { name: t("Discover"), kind: t("Page"), go: () => s.go("discover") },
    { name: t("Modpacks"), kind: t("Page"), go: () => s.go("modpacks") },
    { name: t("Your mods (Installed)"), kind: t("Page"), go: () => s.go("installed") },
    { name: t("Downloads"), kind: t("Page"), go: () => s.go("downloads") },
    { name: t("Key bindings"), kind: t("Page"), go: () => s.go("keys") },
    { name: t("Help Center"), kind: t("Page"), go: () => s.go("help") },
    ...SETTINGS.map(([id, name]) => ({ name: t(name), kind: t("Settings"), go: () => s.go("settings", id) })),
    { name: t("Report a problem"), kind: t("Action"), go: () => s.report() },
    { name: t("Suggest a feature"), kind: t("Action"), go: () => s.suggest() },
    { name: t("Check for updates"), kind: t("Action"), go: () => void s.checkUpdates() },
    ...s.installed.map((i) => ({
      name: i.record.info.name,
      kind: t("Installed"),
      go: () => (mods.some((m) => m.uid === i.record.info.uid) ? s.openMod(i.record.info.uid) : s.go("installed", "all")),
    })),
    ...mods
      .filter((m) => !here.has(m.uid))
      .sort(byFeatured)
      .map((m) => ({ name: m.name, kind: t(CATEGORIES[m.category] ?? "Other"), go: () => s.openMod(m.uid) })),
  ];
  const words = wordsOf(q);
  const hits = all
    .filter((h) => finds(`${h.name} ${h.kind}`, words))
    // A name that starts with the search comes first; otherwise the order above stays.
    .sort((a, b) => Number(b.name.toLowerCase().startsWith(q.toLowerCase())) - Number(a.name.toLowerCase().startsWith(q.toLowerCase())))
    .slice(0, 40);
  const pick = (h?: Hit) => {
    if (!h) return;
    onClose();
    h.go();
  };

  return (
    <Modal title={t("Quick search")} onClose={onClose}>
      <label className="search">
        <Search size={19} aria-hidden />
        <input
          data-focus
          value={q}
          placeholder={t("A mod, a page or a setting")}
          aria-label={t("Quick search")}
          onChange={(e) => {
            setQ(e.target.value);
            setAt(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") pick(hits[at]);
            else if (e.key === "ArrowDown") setAt(Math.min(hits.length - 1, at + 1));
            else if (e.key === "ArrowUp") setAt(Math.max(0, at - 1));
            else return;
            e.preventDefault();
          }}
        />
      </label>
      {hits.length ? (
        <ul className="hits" ref={list}>
          {hits.map((h, i) => (
            <li key={`${h.kind}${h.name}${i}`}>
              <button type="button" className={i === at ? "at" : ""} onMouseMove={() => i !== at && setAt(i)} onClick={() => pick(h)}>
                <span>{h.name}</span>
                <small>{h.kind}</small>
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="soft">{t("Nothing matches.")}</p>
      )}
    </Modal>
  );
}
