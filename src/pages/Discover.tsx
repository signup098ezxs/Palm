import { useEffect, useMemo, useState } from "react";
import { ChevronLeft, ChevronRight, Grid2x2, LayoutGrid, Link2, List, type LucideIcon, RefreshCw, Rows3, Search, Shapes, Trophy, X } from "lucide-react";
import { ago, api, CATEGORIES, SOURCES, type Listed } from "../api";
import { Art, Button, Category, Empty, Fav, Get, Ghosts, ICONS, isNew, isToday, markSeen, Modal, ModCard, ModRow, ModWide, RunnerPick, shownList, SourceTag, StarIt, useStore, wordNow } from "../ui";
import { en, t, tn, tr } from "../i18n";
import { named, said } from "../modtext";
import { modsOfWeek, weekOf } from "../week";
import { Slots } from "../Slots";
import { almostFinds, finds, wordsOf } from "../search";

const proof = (m: Listed) => ({ works: 6, author: 4, early: 3, none: 1, mixed: 0, broken: -6 })[wordNow(m).kind];
const score = (m: Listed) => (m.image ? 8 : 0) + proof(m) + Math.log2(1 + m.stars + m.likes * 2 + wordNow(m).yes);
export const byFeatured = (a: Listed, b: Listed) => score(b) - score(a);

const liked = (m: Listed) => m.stars + m.likes;
const SORTS: Record<string, [string, (a: Listed, b: Listed, stars: Record<string, number>) => number]> = {
  featured: [en("Featured"), byFeatured],
  // Those without a count follow by how liked they are.
  downloads: [en("Most downloaded"), (a, b) => b.downloads - a.downloads || liked(b) - liked(a)],
  starred: [en("Most stars in Palm"), (a, b, n) => (n[b.uid] ?? 0) - (n[a.uid] ?? 0) || liked(b) - liked(a)],
  popular: [en("Most liked"), (a, b) => liked(b) - liked(a)],
  updated: [en("Recently updated"), (a, b) => (b.updated ?? "").localeCompare(a.updated ?? "")],
  listed: [en("Newest"), (a, b) => (b.listed ?? "").localeCompare(a.listed ?? "")],
  name: [en("Name"), (a, b) => a.name.localeCompare(b.name)],
};
/** Palm fetches and installs it by itself; for the others the user presses Download on a website. */
const oneClick = (m: Listed) => !m.beside && !!(m.repo || m.source === "aviary" || /^https:\/\/github\.com\/[^/]+\/[^/]+/.test(m.repoUrl ?? ""));
/** Updated within this many days. */
const WITHIN: [number, string][] = [
  [0, en("Updated any time")],
  [7, en("Updated in the last 7 days")],
  [30, en("Updated in the last 30 days")],
];
const group = (c: string) => (c === "unsorted" ? "other" : c);
/** How Discover lays its mods out. Kept across starts: it is a matter of taste, not of the moment. */
type View = "rows" | "tiles" | "wide" | "big";
const VIEWS: [View, string, LucideIcon][] = [
  ["rows", en("Compact list"), List],
  ["tiles", en("Tiles"), LayoutGrid],
  ["wide", en("List with pictures"), Rows3],
  ["big", en("Large tiles with the summary"), Grid2x2],
];
const VIEW_KEY = "palm.discover.view";

// Kept while the app runs, so going back from a mod lands on the same list.
const kept = { q: "", cat: "", sort: "listed", works: false, saved: false, fresh: false, today: false, hide: false, starred: false, easy: false, clean: false, within: 0, list: "", source: "" };
/** Open Discover on one filter alone. */
export const showOnly = (f: "saved" | "fresh") => Object.assign(kept, { q: "", cat: "", works: false, saved: false, fresh: false, today: false, hide: false, starred: false, easy: false, clean: false, within: 0, list: "", source: "", [f]: true });

const WEEK_KEY = "palm.discover.week";

/** How long each mod stays before the next one comes. */
const WEEK_STAY = 8000;

/** A few mods to look at, above the list. They can be put away until the next ones. */
function Week({ all }: { all: Listed[] }) {
  const s = useStore();
  const week = weekOf(Date.now());
  const [away, setAway] = useState(localStorage.getItem(WEEK_KEY) === String(week));
  const mods = useMemo(() => modsOfWeek(all, week), [all, week]);
  const [at, setAt] = useState(0);
  // Nothing moves while the pointer or the keyboard is on it.
  const [over, setOver] = useState(false);
  const [focused, setFocused] = useState(false);
  const n = mods.length;
  const still = away || over || focused || n < 2 || s.boot.settings.reduceMotion || matchMedia("(prefers-reduced-motion: reduce)").matches;
  useEffect(() => {
    if (still) return;
    const next = setTimeout(() => setAt((i) => i + 1), WEEK_STAY);
    return () => clearTimeout(next);
  }, [still, at]);
  if (away || !n) return null;
  const mod = mods[at % n];
  const before = mods[(at + n - 1) % n];
  const after = mods[(at + 1) % n];
  return (
    <section
      className="week"
      aria-label={t("Mods of the week")}
      onMouseEnter={() => setOver(true)}
      onMouseLeave={() => setOver(false)}
      onFocus={() => setFocused(true)}
      onBlur={(e) => setFocused(e.currentTarget.contains(e.relatedTarget))}
    >
      <div key={mod.uid} className="week-mod">
        <Art mod={mod} />
        <div className="week-text">
          <span className="eyebrow" title={t("New ones every Monday. Palm picks from the best-liked mods that testers or their authors have confirmed.")}>
            <Trophy size={15} aria-hidden /> {t("Mods of the week")}
          </span>
          <h2>
            <button type="button" title={mod.name} onClick={() => s.openMod(mod.uid)}>
              {named(mod)}
            </button>
          </h2>
          <p>{said(mod).summary}</p>
          <div className="week-foot">
            <Category id={mod.category} />
            {mod.author && <small>{t("by {author}", { author: mod.author })}</small>}
            <SourceTag mod={mod} />
          </div>
        </div>
        <div className="week-do">
          <StarIt target={mod.uid} name={mod.name} />
          <Fav mod={mod} />
          <Get mod={mod} />
        </div>
      </div>
      {n > 1 && (
        <div className="week-nav">
          <button type="button" className="icon" aria-label={t("Previous mod: {name}", { name: before.name })} title={t("Previous mod: {name}", { name: before.name })} onClick={() => setAt((at + n - 1) % n)}>
            <ChevronLeft size={18} />
          </button>
          <small>{t("{n} of {total}", { n: (at % n) + 1, total: n })}</small>
          <button type="button" className="icon" aria-label={t("Next mod: {name}", { name: after.name })} title={t("Next mod: {name}", { name: after.name })} onClick={() => setAt((at + 1) % n)}>
            <ChevronRight size={18} />
          </button>
        </div>
      )}
      <button
        type="button"
        className="icon week-x"
        aria-label={t("Hide until next week")}
        title={t("Hide until next week")}
        onClick={() => {
          localStorage.setItem(WEEK_KEY, String(week));
          setAway(true);
        }}
      >
        <X size={16} />
      </button>
    </section>
  );
}

const SITES_KEY = "palm.discover.sites";

/** Most sites start switched off, and nothing else here says they exist. */
function MoreSites({ names }: { names: string[] }) {
  const s = useStore();
  const [away, setAway] = useState(localStorage.getItem(SITES_KEY) === "off");
  if (away || !names.length) return null;
  return (
    <div className="more-sites">
      <span>{tn(names.length, "1 more mod site is turned off: {names}", "{n} more mod sites are turned off: {names}", { names: names.join(", ") })}</span>
      <Button kind="quiet" onClick={() => s.go("settings", "sources")}>
        {t("Choose sources")}
      </Button>
      <button
        type="button"
        className="icon"
        aria-label={t("Dismiss")}
        title={t("Dismiss")}
        onClick={() => {
          localStorage.setItem(SITES_KEY, "off");
          setAway(true);
        }}
      >
        <X size={16} />
      </button>
    </div>
  );
}

export function Discover() {
  const s = useStore();
  const [q, setQ] = useState(kept.q);
  const [cat, setCat] = useState(kept.cat);
  const [sort, setSort] = useState(kept.sort);
  const [works, setWorks] = useState(kept.works);
  const [saved, setSaved] = useState(kept.saved);
  const [fresh, setFresh] = useState(kept.fresh);
  const [today, setToday] = useState(kept.today);
  const [hide, setHide] = useState(kept.hide);
  const [starred, setStarred] = useState(kept.starred);
  const [easy, setEasy] = useState(kept.easy);
  const [clean, setClean] = useState(kept.clean);
  const [within, setWithin] = useState(kept.within);
  const lists = s.boot.settings.lists ?? {};
  const [list, setList] = useState(kept.list in lists ? kept.list : "");
  const [adding, setAdding] = useState(false);
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);
  // Only sources that are switched on, and your own links when there are any.
  const { settings } = s.boot;
  const used = s.boot.sources.filter((x) => (x.optional ? settings.sourcesOn.includes(x.id) : !settings.sourcesOff.includes(x.id))).map((x) => [x.id, x.name]);
  const more = <MoreSites names={s.boot.sources.filter((x) => !used.some(([id]) => id === x.id)).map((x) => x.name)} />;
  const sources = [...used, ...(settings.links.length ? [["link", t(SOURCES.link)]] : [])];
  const [source, setSource] = useState(sources.some(([id]) => id === kept.source) ? kept.source : "");
  Object.assign(kept, { q, cat, sort, works, saved, fresh, today, hide, starred, easy, clean, within, list, source });

  const favs = s.boot.settings.favourites;
  const all = useMemo(() => s.catalogue?.mods ?? [], [s.catalogue]);
  // Every filter except the type, so each type's count says what choosing it would show.
  const matching = useMemo(() => {
    const words = wordsOf(q);
    const here = new Set(s.installed.map((i) => i.record.info.uid));
    const rest = all
      .filter((m) => !works || wordNow(m).status === "yes")
      .filter((m) => !saved || favs.includes(m.uid))
      .filter((m) => !fresh || isNew(m))
      .filter((m) => !today || isToday(m))
      .filter((m) => !hide || !here.has(m.uid))
      .filter((m) => !starred || s.stars.mine.includes(m.uid))
      .filter((m) => !easy || oneClick(m))
      .filter((m) => !clean || !(m.program || m.beside))
      .filter((m) => !within || Date.now() - Date.parse(m.updated ?? "") < within * 86_400_000)
      .filter((m) => !list || (lists[list] ?? []).includes(m.uid))
      .filter((m) => !source || m.source === source)
      .sort((a, b) => SORTS[sort][1](a, b, s.stars.stars));
    const hits = rest.filter((m) => finds(`${m.name} ${m.summary} ${m.author} ${said(m).name} ${said(m).summary}`, words));
    return hits.length ? hits : rest.filter((m) => almostFinds(`${m.name} ${m.author}`, words));
  }, [all, q, sort, works, saved, fresh, today, hide, starred, easy, clean, within, list, lists, source, favs, s.stars, s.installed, s.boot.runner?.name]);
  const shown = matching.filter((m) => !cat || group(m.category) === cat);
  shownList.uids = shown.map((m) => m.uid);
  useEffect(() => () => void (shownList.uids = []), []);
  // What is listed from now on counts as new the next time Palm starts.
  useEffect(() => markSeen, []);
  const cats = Object.keys(CATEGORIES).filter((c) => c !== "unsorted" && all.some((m) => group(m.category) === c));
  const known = settings.runnerExe && s.boot.runner && !s.boot.runner.custom ? s.boot.runner.name : "";
  const filters: [name: string, on: boolean, set: (v: boolean) => void, title: string][] = [
    [t("New in 24 h"), today, setToday, t("First listed in the last 24 hours")],
    [t("New this week"), fresh, setFresh, t("First listed in the last seven days")],
    [known ? t("Works on {runner}", { runner: known }) : t("Works on a supported runner"), works, setWorks, t("Confirmed by testers or by its author")],
    [t("Saved"), saved, setSaved, t("Mods you marked with the heart")],
    [t("Starred by you"), starred, setStarred, t("Mods you gave a star")],
    [t("One-click install"), easy, setEasy, t("Palm downloads and installs these by itself. For the others you press Download on a website.")],
    [t("Without programs"), clean, setClean, t("Leave out mods known to come with a program (.exe)")],
    [t("Hide installed"), hide, setHide, t("Leave out mods you already have")],
  ];
  const filtered = !!(q || cat || list || source || within || filters.some((f) => f[1]));
  const reset = () => {
    setQ("");
    setCat("");
    setWorks(false);
    setSaved(false);
    setFresh(false);
    setToday(false);
    setHide(false);
    setStarred(false);
    setEasy(false);
    setClean(false);
    setWithin(0);
    setList("");
    setSource("");
  };

  const add = async () => {
    setBusy(true);
    const ok = await s.attempt(async () => {
      const m = await api.addLink(link);
      await s.refreshCatalogue(false);
      s.openMod(m.uid);
    });
    setBusy(false);
    if (ok) setAdding(false);
  };

  const [picked, setPicked] = useState(localStorage.getItem(VIEW_KEY));
  const view: View = VIEWS.find(([id]) => id === picked)?.[0] ?? "rows";
  const count = (c: string) => (c ? matching.filter((m) => group(m.category) === c).length : matching.length);
  const tools = (
    <div className="tools">
      <h1 className="ttl">{t("Discover")}</h1>
      <label className="search">
        <Search size={19} aria-hidden />
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={all.length ? t("Search {n} GTA VI mods", { n: all.length }) : t("Search GTA VI mods")} aria-label={t("Search mods")} />
        {q && (
          <button type="button" className="icon" aria-label={t("Clear search")} onClick={() => setQ("")}>
            <X size={16} />
          </button>
        )}
      </label>
      <RunnerPick />
      <select value={sort} onChange={(e) => setSort(e.target.value)} aria-label={t("Sort by")} title={t("Sort by")}>
        {Object.entries(SORTS).map(([id, [name]]) => (
          <option key={id} value={id}>
            {t(name)}
          </option>
        ))}
      </select>
      {sources.length > 1 && (
        <select value={source} onChange={(e) => setSource(e.target.value)} aria-label={t("Source")}>
          <option value="">{t("All sources")}</option>
          {sources.map(([id, name]) => (
            <option key={id} value={id}>
              {name}
            </option>
          ))}
        </select>
      )}
      {Object.keys(lists).length > 0 && (
        <select value={list} onChange={(e) => setList(e.target.value)} aria-label={t("Show a list")}>
          <option value="">{t("All mods, no list")}</option>
          {Object.keys(lists).map((l) => (
            <option key={l} value={l}>
              {t("List: {name}", { name: l })}
            </option>
          ))}
        </select>
      )}
      <button type="button" className="icon box" aria-label={t("Add a mod by link")} title={t("Add a mod by link")} onClick={() => setAdding(true)}>
        <Link2 size={18} />
      </button>
      <button type="button" className="icon box" aria-label={t("Refresh")} title={t("Refresh")} disabled={s.loading} onClick={() => void s.refreshCatalogue(true)}>
        <RefreshCw size={18} className={s.loading ? "spin" : ""} />
      </button>
      <div className="views" role="group" aria-label={t("View")}>
        {VIEWS.map(([id, name, Icon]) => (
          <button
            key={id}
            type="button"
            aria-pressed={view === id}
            aria-label={t(name)}
            title={t(name)}
            onClick={() => {
              localStorage.setItem(VIEW_KEY, id);
              setPicked(id);
            }}
          >
            <Icon size={18} />
          </button>
        ))}
      </div>
    </div>
  );
  const chips = (
    <div className="chips" role="group" aria-label={t("Filters")}>
      {filters.map(([name, on, set, title]) => (
        <button key={name} type="button" aria-pressed={on} title={title} onClick={() => set(!on)}>
          {name}
        </button>
      ))}
      <select value={within} onChange={(e) => setWithin(Number(e.target.value))} aria-label={t("Last update")} title={t("Last update")}>
        {WITHIN.map(([days, name]) => (
          <option key={days} value={days}>
            {t(name)}
          </option>
        ))}
      </select>
      {filtered && (
        <Button kind="quiet" onClick={reset}>
          {t("Clear filters")}
        </Button>
      )}
      <small className="apart">{tn(shown.length, "1 mod", "{n} mods")}</small>
    </div>
  );
  // Someone who searches or filters is after something else.
  const best = !filtered && <Week all={all} />;
  const notes = s.catalogue?.sources
    .filter((x) => x.error || x.stale)
    .map((x) => (
      <div key={x.id} className="note">
        <p>
          {x.error
            ? t("{source} could not be read: {why}", { source: s.boot.sources.find((i) => i.id === x.id)?.name ?? x.id, why: tr(x.error) })
            : t("{source} cannot be reached. Showing the list from {when}.", { source: s.boot.sources.find((i) => i.id === x.id)?.name ?? x.id, when: ago(x.fetchedAt) })}
        </p>
      </div>
    ));
  const results = shown.length ? (
    view === "rows" ? (
      <div className="mlist">
        <div className="mhead" aria-hidden>
          <span />
          <span>{t("Mod")}</span>
          <span>{t("Type")}</span>
          <span>{t("Runners")}</span>
          <span>{t("Version")}</span>
          <span>{t("Popularity")}</span>
          <span>{t("Updated")}</span>
        </div>
        <Slots key={view} mods={shown} className="mrows">
          {(m) => <ModRow mod={m} />}
        </Slots>
      </div>
    ) : view === "wide" ? (
      <Slots key={view} mods={shown} className="rows">
        {(m) => <ModWide mod={m} />}
      </Slots>
    ) : (
      <Slots key={view} mods={shown} className={view === "big" ? "grid big" : "grid"}>
        {(m) => <ModCard mod={m} full={view === "big"} />}
      </Slots>
    )
  ) : s.loading || !s.catalogue ? (
    view === "rows" ? (
      <div className="mlist" aria-hidden>
        {Array.from({ length: 8 }, (_, i) => (
          <div key={i} className="mrow ghost" />
        ))}
      </div>
    ) : (
      <Ghosts n={9} />
    )
  ) : all.length ? (
    <Empty title={t("No mods match")} text={saved && !favs.length ? t("Press the heart on a mod to save it for later.") : t("Try fewer words or another category.")}>
      <Button onClick={reset}>{t("Show all mods")}</Button>
    </Empty>
  ) : (
    <Empty title={t("No mods to show")} text={t("No source could be read. Check your connection and refresh.")} />
  );

  return (
    <>
      <div className="disc">
        <section className="disc-main">
          {tools}
          {best}
          <div className="cats" role="group" aria-label={t("Type of mod")}>
            {["", ...cats].map((c) => {
              const Icon = (c ? ICONS[c] : LayoutGrid) ?? Shapes;
              return (
                <button key={c || "all"} type="button" aria-pressed={cat === c} className={c ? `c-${c}` : ""} onClick={() => setCat(c)}>
                  <Icon size={17} aria-hidden />
                  <span>{c ? t(CATEGORIES[c]) : t("All mods")}</span>
                  <small>{count(c)}</small>
                </button>
              );
            })}
          </div>
          {chips}
          {more}
          {notes}
          {results}
        </section>
      </div>
      {adding && (
        <Modal
          title={t("Add a mod by link")}
          onClose={() => setAdding(false)}
          foot={
            <Button kind="main" busy={busy} disabled={!link.trim()} onClick={add}>
              {t("Add mod")}
            </Button>
          }
        >
          <label className="field">
            {t("Repository address")}
            <input data-focus value={link} onChange={(e) => setLink(e.target.value)} placeholder="https://github.com/author/mod" />
          </label>
          <p className="soft">{t("Nobody has reviewed mods you add yourself. Only add ones you trust.")}</p>
        </Modal>
      )}
    </>
  );
}
