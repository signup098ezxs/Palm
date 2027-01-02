import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Ban, Car, Check, RotateCw, Save, CircleHelp, Download, Gamepad2, Hammer, Heart, ListPlus, Loader2, type LucideIcon, Map as MapIcon, Palmtree, Plug, Radio, Shapes, Shirt, SlidersHorizontal, Sparkles, Star, ThumbsUp, Trash2, TriangleAlert, Users, Wrench, X } from "lucide-react";
import { ago, api, CATEGORIES, day, SOURCES, thumb, VICEHOOK, VISE, type Boot, type Catalogue, type Draft, type Finding, type Installed, type Item, type Listed, type ModInfo, type Report, type Stars, type Updates, type Word } from "./api";
import type { Job, Target } from "./install";
import type { usePacks } from "./packs";
import type { AiCase } from "./pages/AskAi";
import { en, locale, t, tn, tr } from "./i18n";
import { named, said } from "./modtext";
import { play } from "./sound";

export type Page = "home" | "discover" | "modpacks" | "installed" | "downloads" | "runners" | "keys" | "help" | "settings";

export type Store = {
  boot: Boot;
  setBoot: (b: Boot) => void;
  catalogue: Catalogue | null;
  loading: boolean;
  refreshCatalogue: (fresh: boolean) => Promise<void>;
  installed: Installed[];
  updates: Updates | null;
  checkUpdates: () => Promise<void>;
  /** Read the disk again: installed mods, runner state, files. */
  reload: () => Promise<void>;
  /** Grows by one on every reload, for pages that load their own data. */
  tick: number;
  /** A newer Palm version that can be installed now. */
  setPalmUpdate: (v: string | null) => void;
  items: Item[];
  page: Page;
  /** Open a page, on one of its tabs when named. */
  go: (p: Page, view?: string) => void;
  /** The tab last used on each page. */
  views: Partial<Record<Page, string>>;
  setView: (p: Page, view: string) => void;
  /** Start the game, open the launcher, or ask for one when none is known. */
  playGame: () => void;
  /** Show and install mods for another runner set up before, such as Shadder. */
  useRunner: (exe: string) => Promise<void>;
  starting: boolean;
  openMod: (uid: string) => void;
  stars: Stars;
  star: (target: string, on: boolean) => Promise<void>;
  /** Show another mod in place of the one open, keeping the way back to the list. */
  stepMod: (uid: string) => void;
  jobs: Record<string, Job>;
  install: (t: Target) => void;
  /** The modpack being installed, and how to start one. */
  packs: ReturnType<typeof usePacks>;
  /** Install the version these mods had once more, one after the other, because files of theirs are gone. */
  putBack: (list: Installed[]) => void;
  toast: (text: string, bad?: boolean) => void;
  /** Open a ready request for an AI assistant about a problem. */
  askAi: (c: AiCase) => void;
  /** Open "Report a problem", filled in as far as known. */
  report: (start?: Partial<Draft>) => void;
  /** Open "Suggest a feature". */
  suggest: () => void;
  /** Run something, showing any failure. Returns whether it worked. */
  attempt: (f: () => Promise<unknown>, done?: string) => Promise<boolean>;
};

export const Ctx = createContext<Store>(null!);

/** The mods the browse view shows right now, in order, so a mod opened from it can step to its neighbours.
 * `from` and `to` are the entries near the window, which Back builds at once. */
export const shownList = { uids: [] as string[], from: 0, to: 24 };
export const useStore = () => useContext(Ctx);

export function Button({
  kind = "plain",
  icon,
  busy,
  children,
  ...rest
}: { kind?: "main" | "plain" | "quiet" | "danger" | "fix"; icon?: ReactNode; busy?: boolean } & React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button {...rest} type="button" className={`btn ${kind} ${rest.className ?? ""}`} disabled={rest.disabled || busy}>
      {busy ? <Loader2 size={16} className="spin" /> : icon}
      {children}
    </button>
  );
}

/** Closes Palm and starts it again. Off while something is being installed, so no change is cut short. */
export function Restart() {
  const s = useStore();
  const busy = Object.keys(s.jobs).length > 0;
  return (
    <div className="restart">
      <Button icon={<RotateCw size={15} />} disabled={busy} title={busy ? t("Wait until the running install is done") : undefined} onClick={() => void s.attempt(() => api.restart())}>
        {t("Restart Palm")}
      </Button>
    </div>
  );
}

export function Switch({ on, label, onChange, disabled }: { on: boolean; label: string; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      title={label}
      className="switch"
      disabled={disabled}
      onClick={() => onChange(!on)}
    >
      <i />
    </button>
  );
}

/** The one tab bar used on every page. A count of zero is not shown. */
export function Tabs({ label, value, onChange, items }: { label: string; value: string; onChange: (id: string) => void; items: [id: string, name: string, count?: number][] }) {
  return (
    <div className="tabs" role="group" aria-label={label}>
      {items.map(([id, name, count]) => (
        <button key={id} type="button" aria-pressed={id === value} onClick={() => onChange(id)}>
          {name}
          {!!count && <i>{count}</i>}
        </button>
      ))}
    </div>
  );
}

export const playLabel = (b: Boot) =>
  b.runner?.running ? t("Playing") : !b.launcher ? t("Choose your launcher") : b.launcher.direct ? t("Play") : t("Open {name}", { name: b.launcher.name });

const PHASE: Record<Job["phase"], string> = {
  start: en("Starting"),
  download: en("Downloading"),
  verify: en("Verifying"),
  ask: en("Waiting for you"),
  install: en("Installing"),
  done: en("Installed"),
};

/** Install, then its own progress bar, then a tick. */
export function Get({ mod, big }: { mod: Pick<ModInfo, "uid" | "name"> & Partial<Pick<ModInfo, "beside" | "program" | "page" | "repoUrl">>; big?: boolean }) {
  const s = useStore();
  const job = s.jobs[mod.uid];
  const here = s.installed.find((i) => i.record.info.uid === mod.uid);
  // VISE or ViceHook put there by hand is installed too, without a record.
  const base = mod.uid === VISE ? (s.boot.runner?.vise ? "vise" : "") : mod.uid === VICEHOOK ? (s.boot.runner?.vicehookNative ? "vicehook" : "") : "";
  const update = here ? s.updates?.updates[here.record.id] : base && s.updates?.updates[`foundation:${base}`];
  const cls = `get ${big ? "big" : ""}`;
  if (job)
    return (
      <span className={`${cls} ${job.phase === "done" ? "done" : "busy"} ${job.phase}`} role="status">
        <i style={{ scale: `${job.phase === "start" ? 0 : job.pct} 1` }} />
        <span>
          {job.phase === "done" && <Check size={16} strokeWidth={3} />}
          {t(PHASE[job.phase])}
          {job.phase === "download" && job.pct > 0 ? ` ${Math.round(job.pct * 100)}%` : ""}
        </span>
      </span>
    );
  if ((here || base) && !update)
    return (
      <span className={`${cls} have`}>
        <Check size={15} /> {t("Installed")}
      </span>
    );
  return (
    <button
      type="button"
      className={cls}
      aria-label={update ? t("Update {name}", { name: mod.name }) : t("Install {name}", { name: mod.name })}
      onClick={() => {
        if (s.boot.runner) return s.install({ key: mod.uid, name: mod.name });
        s.toast(t("Set up a runner first, so Palm knows where to install mods."), true);
        s.go("settings", "folders");
      }}
    >
      <Download size={big ? 18 : 15} />
      {update ? t("Update") : t("Install")}
    </button>
  );
}

/** One icon per kind of mod. */
export const ICONS: Record<string, LucideIcon> = {
  fun: Gamepad2,
  graphics: Sparkles,
  vehicles: Car,
  characters: Shirt,
  audio: Radio,
  maps: MapIcon,
  menus: SlidersHorizontal,
  hooks: Plug,
  fixes: Wrench,
  multiplayer: Users,
  saves: Save,
  tools: Hammer,
  other: Shapes,
};

/** How wide a copy each place takes: about twice what it shows, so it stays sharp on a scaled screen. As in small.rs. */
const WIDTHS = { row: 240, tile: 560, large: 800 };

/** The author's own picture. Without one, a cover drawn from the mod's name and kind. */
export function Art({ mod, big, size = "tile" }: { mod: Pick<ModInfo, "image" | "name" | "category">; /** The author's own file, for a mod's page. */ big?: boolean; size?: keyof typeof WIDTHS }) {
  const [got, setGot] = useState<{ of?: string | null; look: "" | "fill" | "fit" | "bad" }>({ look: "" });
  // Kept with its picture instead of reset by an effect: a saved picture is loaded before that would run.
  const state = got.of === mod.image ? got.look : "";
  const setState = (look: typeof got.look) => setGot({ of: mod.image, look });
  const none = !mod.image || state === "bad";
  const Icon = ICONS[mod.category] ?? Palmtree;
  return (
    <div className={`art ${big ? "big" : ""} ${none ? "none" : state}`}>
      {none ? (
        <span className={`cover c-${mod.category}`} title={t("No preview from the author")} aria-hidden>
          <Icon strokeWidth={1.2} />
          <b>{mod.name}</b>
        </span>
      ) : (
        <img
          src={thumb(mod.image!, big ? undefined : WIDTHS[size])}
          alt=""
          loading="lazy"
          decoding="async"
          onError={() => setState("bad")}
          onLoad={(e) => {
            const { naturalWidth: w, naturalHeight: h } = e.currentTarget;
            // Logos and long banners are shown whole instead of being cropped.
            setState(w < (big ? 480 : Math.min(480, WIDTHS[size])) || w / h < 1.2 || w / h > 2.6 ? "fit" : "fill");
          }}
        />
      )}
    </div>
  );
}

export const Category = ({ id }: { id: string }) => <span className={`cat c-${id}`}>{t(CATEGORIES[id] ?? "Other")}</span>;

const WORD_LABEL: Record<Word["status"], string> = {
  yes: en("Supported"),
  no: en("Not supported"),
  unknown: en("Unknown"),
};
const WORD_ICON: Record<Word["status"], LucideIcon> = { yes: Check, no: X, unknown: CircleHelp };

/** The runner in use, for lists that are sorted and filtered outside a component. Set by the app. */
export const inUse = { runner: "", vodka: false };
/** Vodka is discontinued: only who still has it set up sees its marks. */
const current = (words: Word[]) => words.filter((w) => w.runner !== "Vodka" || inUse.vodka);
/** What is known about a mod on the runner in use. While no known runner is, the best word of any. */
export const wordNow = (m: { runners: Word[] }) => {
  const words = current(m.runners);
  return words.find((w) => w.runner === inUse.runner) ?? words.find((w) => w.status === "yes") ?? words[0];
};

/** Does it work on this runner. The mark is never a colour alone, and the title says how Palm knows. */
export function Run({ word, short }: { word: Word; short?: boolean }) {
  const Icon = WORD_ICON[word.status];
  const label = `${word.runner}: ${t(WORD_LABEL[word.status])}. ${tr(word.text)}.`;
  return (
    <span className={`run ${word.status} ${word.runner === inUse.runner ? "now" : ""}`} role="img" aria-label={label} title={label}>
      <Icon size={12} strokeWidth={2.6} aria-hidden />
      {short ? word.runner.replace(/(\w)\w*\W*/g, "$1") : word.runner}
    </span>
  );
}

/** Every runner Palm knows, each with its own mark. */
export const Runs = ({ words, short }: { words: Word[]; short?: boolean }) => (
  <span className="runs">
    {current(words).map((w) => (
      <Run key={w.runner} word={w} short={short} />
    ))}
  </span>
);

/** The same in full: what is known about each runner, and from whom. */
export function RunList({ words }: { words: Word[] }) {
  return (
    <ul className="run-list">
      {current(words).map((w) => (
        <li key={w.runner}>
          <Run word={w} />
          <div>
            <b>{t(WORD_LABEL[w.status])}</b>
            <small>{tr(w.text)}</small>
            {w.quote && <small className="quote">“{w.quote}”</small>}
          </div>
        </li>
      ))}
    </ul>
  );
}

const LEVEL = {
  block: { icon: Ban, name: en("Problem") },
  warn: { icon: TriangleAlert, name: en("Possible problem") },
  unknown: { icon: CircleHelp, name: en("Not known") },
  pass: { icon: Check, name: en("Checked") },
} as const;

const BASIS = {
  checked: en("Checked on this PC"),
  testers: en("Reported by testers"),
  author: en("Stated by the author"),
  none: en("No information"),
} as const;

/** Finding nothing wrong is not the same as working, so only testers' word turns this green. */
const proven = (r: Report) => r.findings.some((f) => f.level === "pass" && f.basis === "testers");

/** What is wrong, by name: a missing loader or a wrong folder is no conflict. */
export const verdictText = (r: Report) =>
  r.verdict === "red"
    ? tr(r.findings.find((f) => f.level === "block")?.title)
    : r.verdict === "yellow"
      ? t("Potential issues")
      : proven(r)
        ? t("Works for testers, no known conflicts")
        : t("No conflicts found, but not proven by testers");

export const verdictLook = (r: Report) => (r.verdict === "red" ? "bad" : r.verdict === "yellow" ? "warn" : proven(r) ? "ok" : "unsure");

/** Installed mods that were last known to work with another game version. */
export const gameMoved = (i: Installed) => i.health.findings.some((f) => f.fix === "seen");
export function Findings({ list }: { list: Finding[] }) {
  return (
    <ul className="findings">
      {list.map((f, i) => {
        const L = LEVEL[f.level];
        return (
          <li key={i} className={f.level}>
            <L.icon size={17} aria-label={t(L.name)} />
            <div>
              <b>{tr(f.title)}</b>
              <p>{tr(f.detail)}</p>
              {f.mods.length > 0 && <p>{t("Mods: {list}", { list: f.mods.join(", ") })}</p>}
              {f.files.length > 0 && (
                <details open={f.files.length <= 3}>
                  <summary>
                    {tn(f.files.length, "1 file", "{n} files")}
                  </summary>
                  <ul className="paths">
                    {f.files.map((p) => (
                      <li key={p}>{p}</li>
                    ))}
                  </ul>
                </details>
              )}
              {f.risk && (
                <p>
                  <em>{t("What could happen:")}</em> {tr(f.risk)}
                </p>
              )}
              {f.advice && (
                <p>
                  <em>{t("What to do:")}</em> {tr(f.advice)}
                </p>
              )}
              <small>
                {f.security ? t("Security") : t("Compatibility")} · {f.by ?? t(BASIS[f.basis])}
              </small>
            </div>
          </li>
        );
      })}
    </ul>
  );
}

/** On the dark area around a dialog. It belongs to the dialog itself, so the place decides. A key press has none. */
const beside = (e: React.MouseEvent) => {
  const r = e.currentTarget.getBoundingClientRect();
  return e.target === e.currentTarget && e.button === 0 && (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom);
};

/** The browser's own modal dialog: it keeps focus inside and closes on Escape and on a click beside it. */
export function Modal({ title, onClose, locked, dirty, wide, glass, side, children, foot }: { title: string; onClose: () => void; locked?: boolean; /** Holds changes that are not saved: a click beside it keeps it open. */ dirty?: boolean; wide?: boolean; glass?: boolean; /** A panel along the right edge. */ side?: boolean; children: ReactNode; foot?: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current!;
    if (!d.open) d.showModal();
    // The field to type in, or the dialog itself; otherwise the close button starts out highlighted.
    (d.querySelector<HTMLElement>("[data-focus]") ?? d).focus();
    play("open");
    return () => d.close();
  }, []);
  // A press that starts on text inside and ends outside, such as selecting, must not close it.
  const outside = useRef(false);
  // Nor may a stray click throw away what was typed into a form. Escape, Back and the X still close it.
  const typed = useRef(false);
  // Fade out first, unless motion is off.
  const shut = () => {
    const d = ref.current!;
    if (d.classList.contains("closing")) return;
    play("close");
    if (matchMedia("(prefers-reduced-motion: reduce)").matches || document.documentElement.dataset.still === "true") return onClose();
    d.classList.add("closing");
    setTimeout(onClose, 140);
  };
  return (
    <dialog
      ref={ref}
      tabIndex={-1}
      className={[wide && "wide", glass && "glass", side && "side"].filter(Boolean).join(" ")}
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault();
        if (!locked) shut();
      }}
      onPointerDown={(e) => (outside.current = beside(e))}
      onClick={(e) => outside.current && beside(e) && !locked && !dirty && !typed.current && shut()}
      onInput={(e) => (typed.current ||= !!(e.target as HTMLElement).closest(".field"))}
    >
      <header>
        <h2>{title}</h2>
        <button type="button" className="icon" aria-label={t("Close")} onClick={shut} disabled={locked}>
          <X size={18} />
        </button>
      </header>
      <div className="body">{children}</div>
      {foot && <footer>{foot}</footer>}
    </dialog>
  );
}

export function Head({ title, text, children }: { title: string; text?: string; children?: ReactNode }) {
  return (
    <header className="head">
      <div>
        <h1>{title}</h1>
        {text && <p>{text}</p>}
      </div>
      <div className="acts">{children}</div>
    </header>
  );
}

export function Empty({ title, text, children }: { title: string; text: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <Palmtree size={38} strokeWidth={1.3} aria-hidden />
      <b>{title}</b>
      <p>{text}</p>
      {children}
    </div>
  );
}

/** Star a mod or a modpack, for everyone to see. `n`: what the list said, until this PC knows better. */
export function StarIt({ target, name, n = 0 }: { target: string; name: string; n?: number }) {
  const s = useStore();
  const [busy, setBusy] = useState(false);
  // Files and links of the user's own are on no list others see.
  if (/^(file|link):/.test(target)) return null;
  const on = s.stars.mine.includes(target);
  const count = s.stars.stars[target] ?? n;
  const label = on ? t("Take back your star for {name}", { name }) : t("Give {name} a star", { name });
  return (
    <button
      type="button"
      className="star-it"
      aria-pressed={on}
      aria-label={`${label}. ${tn(count, "1 star in Palm", "{n} stars in Palm")}`}
      title={`${label}\n${tn(count, "1 star in Palm", "{n} stars in Palm")}`}
      disabled={busy}
      onClick={() => {
        setBusy(true);
        void s.star(target, !on).finally(() => setBusy(false));
      }}
    >
      <Star size={16} fill={on ? "currentColor" : "none"} aria-hidden />
      {count > 0 && short(count)}
    </button>
  );
}

/** Save a mod for later. */
export function Fav({ mod }: { mod: Pick<ModInfo, "uid" | "name"> }) {
  const s = useStore();
  const { settings } = s.boot;
  const on = settings.favourites.includes(mod.uid);
  const label = on ? t("Remove {name} from saved", { name: mod.name }) : t("Save {name} for later", { name: mod.name });
  return (
    <button
      type="button"
      className="icon fav"
      aria-pressed={on}
      aria-label={label}
      title={label}
      onClick={() =>
        void s.attempt(async () =>
          s.setBoot(
            await api.saveSettings({
              ...settings,
              favourites: on ? settings.favourites.filter((u) => u !== mod.uid) : [...settings.favourites, mod.uid],
            }),
          ),
        )
      }
    >
      <Heart size={17} fill={on ? "currentColor" : "none"} />
    </button>
  );
}

/** Put a mod on the user's own lists, or take it off. Lists only remember mods; mod sets switch installed ones. */
export function Lists({ mod }: { mod: Pick<ModInfo, "uid" | "name"> }) {
  const s = useStore();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const { settings } = s.boot;
  const lists = settings.lists ?? {};
  const on = Object.values(lists).some((l) => l.includes(mod.uid));
  const save = (next: Record<string, string[]>, done?: string) => void s.attempt(async () => s.setBoot(await api.saveSettings({ ...settings, lists: next })), done);
  const flip = (list: string) => {
    const has = lists[list].includes(mod.uid);
    save({ ...lists, [list]: has ? lists[list].filter((u) => u !== mod.uid) : [...lists[list], mod.uid] });
  };
  const free = name.trim();
  const add = () => {
    if (!free) return;
    save({ ...lists, [free]: [...new Set([...(lists[free] ?? []), mod.uid])] }, t("{name} is on {list}", { name: mod.name, list: free }));
    setName("");
  };
  const label = t("Add {name} to a list", { name: mod.name });
  return (
    <>
      <button type="button" className="icon lists" aria-pressed={on} aria-label={label} title={label} onClick={() => setOpen(true)}>
        <ListPlus size={17} />
      </button>
      {open && (
        <Modal title={t("Your lists")} onClose={() => setOpen(false)}>
          <p className="soft">{t("Lists remember mods for you, installed or not, such as ones to try later. They change nothing. Mod sets are different: they switch your installed mods on and off.")}</p>
          {Object.keys(lists).map((l) => (
            <div key={l} className="row">
              <label className="check">
                <input type="checkbox" checked={lists[l].includes(mod.uid)} onChange={() => flip(l)} /> {l} <small className="soft">{lists[l].length}</small>
              </label>
              <button type="button" className="icon" aria-label={t("Delete the list {name}", { name: l })} title={t("Delete the list {name}", { name: l })} onClick={() => {
                const { [l]: _, ...rest } = lists;
                save(rest, t("List {name} deleted", { name: l }));
              }}>
                <Trash2 size={15} />
              </button>
            </div>
          ))}
          <label className="field">
            {t("New list")}
            <div className="row">
              <input data-focus maxLength={40} value={name} placeholder={t("Try later")} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && add()} />
              <Button kind="main" disabled={!free} onClick={add}>
                {t("Add to new list")}
              </Button>
            </div>
          </label>
        </Modal>
      )}
    </>
  );
}

/** First listed within the last week. */
export const isNew = (m: Listed) => !!m.listed && Date.now() - Date.parse(m.listed) < 7 * 86400_000;

/** First listed within the last 24 hours. */
export const isToday = (m: Listed) => !!m.listed && Date.now() - Date.parse(m.listed) < 86400_000;

// When Discover was last open, read once so the marks hold while the app runs.
const SEEN = "palm.seen";
// Without an earlier visit nothing counts as unseen, or the first start would mark a whole week.
const seenAt = Number(localStorage.getItem(SEEN)) || Date.now();
/** Listed since you last looked at Discover. */
export const isUnseen = (m: Listed) => isNew(m) && Date.parse(m.listed!) > seenAt;
export const markSeen = () => localStorage.setItem(SEEN, String(Date.now()));

/** Two letters per source, so a tile names its source without a line of text. */
export const SOURCE_MARK: Record<string, string> = { portwatch: "PW", github: "GH", gta6mods: "IO", gta6modsfr: "FR", gtahub: "GT", aviary: "AV", libertycity: "LC", vicemods: "VM", link: "LN", file: "PC" };
export function SourceMark({ id }: { id: string }) {
  const name = t(SOURCES[id] ?? id);
  return (
    <span className="mark" data-src={id} role="img" aria-label={t("Source: {name}", { name })} title={t("Source: {name}", { name })}>
      {SOURCE_MARK[id] ?? id.slice(0, 2).toUpperCase()}
    </span>
  );
}

/** Where a mod is listed, as a small icon, with the counts that source gives: stars, likes, downloads. */
export function SourceTag({ mod }: { mod: Listed }) {
  const counts: [typeof Star, number, string][] = [
    [Star, mod.stars, t("{n} stars on GitHub", { n: mod.stars })],
    [ThumbsUp, mod.likes, t("{n} likes on PortWatch", { n: mod.likes })],
    [Download, mod.downloads ?? 0, t("{n} downloads", { n: mod.downloads ?? 0 })],
  ];
  return (
    <span className="src">
      {counts
        .filter(([, n]) => n > 0)
        .map(([I, n, label]) => (
          <span key={label} role="img" aria-label={label} title={label}>
            <I size={13} aria-hidden />
            {short(n)}
          </span>
        ))}
      <SourceMark id={mod.source} />
    </span>
  );
}

/** A mod as a tile. `full` adds its summary, for the view with three large tiles a row. */
export function ModCard({ mod, full }: { mod: Listed; full?: boolean }) {
  const s = useStore();
  return (
    <article className="card">
      <Art mod={mod} size={full ? "large" : "tile"} />
      {isToday(mod) ? (
        <span className="new" title={t("First listed in the last 24 hours")}>
          <Star size={13} fill="currentColor" aria-hidden /> {t("New · 24 h")}
        </span>
      ) : isUnseen(mod) ? (
        <span className="new" title={t("Listed since you last looked at Discover")}>
          <Star size={13} fill="currentColor" aria-hidden /> {t("New for you")}
        </span>
      ) : (
        isNew(mod) && (
          <span className="new seen" title={t("First listed in the last seven days")}>
            <Star size={13} aria-hidden /> {t("New")}
          </span>
        )
      )}
      <StarIt target={mod.uid} name={mod.name} />
      <Fav mod={mod} />
      <Lists mod={mod} />
      <div className="info">
        <div className="top">
          <Category id={mod.category} />
          <SourceTag mod={mod} />
        </div>
        <h3>
          <button type="button" title={mod.name} onClick={() => s.openMod(mod.uid)}>
            {named(mod)}
          </button>
        </h3>
        <small className="dates">
          {[
            mod.version && (/^v?\d/.test(mod.version) ? mod.version.replace(/^v?/, "v") : mod.version),
            mod.listed && t("released {date}", { date: day(mod.listed) }),
            mod.updated && day(mod.updated) !== day(mod.listed) && t("updated {date}", { date: day(mod.updated) }),
          ]
            .filter(Boolean)
            .join(" · ") || " "}
        </small>
        {full && <p className="sum">{said(mod).summary}</p>}
        <Runs words={mod.runners} />
        <div className="by">
          <small>{mod.author}</small>
          <Get mod={mod} />
        </div>
      </div>
    </article>
  );
}

/** Which runner's mods Palm shows, with a switch when more than one is set up. */
export function RunnerPick() {
  const s = useStore();
  const { runner, targets, settings } = s.boot;
  // The list's name, so a test build reads "Vodka test".
  const own = targets.find((x) => x.current)?.name ?? runner?.name ?? "";
  const name = runner ? (runner.running ? t("{name} is running", { name: tr(own) }) : `${tr(own)} ${runner.version ?? ""}`.trim()) : t("No runner set up");
  return (
    <div className="runner-pick" title={t("Palm shows and installs mods for this runner")}>
      <span className={`dot ${runner ? (runner.running ? "warn" : "ok") : "bad"}`} />
      {targets.length > 1 ? (
        <select value={settings.runnerExe ?? ""} aria-label={t("Runner whose mods Palm shows")} onChange={(e) => void s.useRunner(e.target.value)}>
          {targets.map((x) => (
            <option key={x.exe} value={x.exe} disabled={!!x.error}>
              {x.current ? name : `${tr(x.name)} ${x.version ?? ""}`.trim()}
            </option>
          ))}
        </select>
      ) : runner ? (
        <span>{name}</span>
      ) : (
        <button type="button" onClick={() => s.go("runners")}>
          {name}
        </button>
      )}
    </div>
  );
}

const short = (n: number) => new Intl.NumberFormat(locale(), { notation: "compact", maximumFractionDigits: 1 }).format(n);

/** The one number that says how many people use a mod: downloads where the site counts them. */
export function Reach({ mod }: { mod: Pick<ModInfo, "downloads" | "stars" | "likes"> }) {
  const [Icon, n, label] = mod.downloads
    ? [Download, mod.downloads, t("{n} downloads", { n: mod.downloads })]
    : mod.stars
      ? [Star, mod.stars, t("{n} stars on GitHub", { n: mod.stars })]
      : [Heart, mod.likes, t("{n} likes", { n: mod.likes })];
  return n ? (
    <span className="reach" title={label}>
      <Icon size={13} aria-hidden />
      {short(n)}
    </span>
  ) : (
    <span className="reach none">–</span>
  );
}

/** A listed mod as a wide row: picture, what it is, who tested it, and the button. */
export function ModWide({ mod }: { mod: Listed }) {
  const s = useStore();
  const dates = [
    mod.version && (/^v?\d/.test(mod.version) ? mod.version.replace(/^v?/, "v") : mod.version),
    mod.listed && t("released {date}", { date: day(mod.listed) }),
    mod.updated && day(mod.updated) !== day(mod.listed) && t("updated {date}", { date: day(mod.updated) }),
  ].filter(Boolean);
  return (
    <article className="rowcard">
      <button type="button" className="shot" tabIndex={-1} aria-hidden onClick={() => s.openMod(mod.uid)}>
        <Art mod={mod} />
      </button>
      {isToday(mod) ? (
        <span className="new" title={t("First listed in the last 24 hours")}>
          <Star size={13} fill="currentColor" aria-hidden /> {t("New · 24 h")}
        </span>
      ) : isUnseen(mod) ? (
        <span className="new" title={t("Listed since you last looked at Discover")}>
          <Star size={13} fill="currentColor" aria-hidden /> {t("New for you")}
        </span>
      ) : (
        isNew(mod) && (
          <span className="new seen" title={t("First listed in the last seven days")}>
            <Star size={13} aria-hidden /> {t("New")}
          </span>
        )
      )}
      <div className="body">
        <div className="head">
          <h3>
            <button type="button" title={mod.name} onClick={() => s.openMod(mod.uid)}>
              {named(mod)}
            </button>
            {mod.author && <small>{t("by {author}", { author: mod.author })}</small>}
          </h3>
          <span className="acts">
            <StarIt target={mod.uid} name={mod.name} />
            <Lists mod={mod} />
            <Fav mod={mod} />
          </span>
        </div>
        {mod.summary && <p className="sum">{said(mod).summary}</p>}
        <div className="tags">
          <Category id={mod.category} />
          <Runs words={mod.runners} />
          <SourceTag mod={mod} />
        </div>
        <div className="foot">
          <small>{dates.join(" · ")}</small>
          <Get mod={mod} />
        </div>
      </div>
    </article>
  );
}

/** A mod as one line of the list: the compact layout's Discover. */
export function ModRow({ mod }: { mod: Listed }) {
  const s = useStore();
  return (
    <article className="mrow">
      <Art mod={mod} size="row" />
      <div className="who">
        <h3>
          <button type="button" title={mod.name} onClick={() => s.openMod(mod.uid)}>
            {named(mod)}
          </button>
          {isNew(mod) && <span className="new">{t("New")}</span>}
        </h3>
        <small>
          {t("by {author}", { author: mod.author || t("unknown") })}
          {mod.summary && <span> · {said(mod).summary}</span>}
        </small>
      </div>
      <Category id={mod.category} />
      <Runs words={mod.runners} short />
      <span className="ver" title={t("Version")}>
        {mod.version ? (/^\d/.test(mod.version) ? `v${mod.version}` : mod.version) : "–"}
      </span>
      <Reach mod={mod} />
      <span className="when" title={t("Updated")}>
        {mod.updated ? ago(mod.updated) : "–"}
      </span>
      <StarIt target={mod.uid} name={mod.name} />
      <Fav mod={mod} />
      <Get mod={mod} />
    </article>
  );
}

export const Ghosts = ({ n }: { n: number }) => (
  <div className="grid" aria-hidden>
    {Array.from({ length: n }, (_, i) => (
      <div key={i} className="card ghost" />
    ))}
  </div>
);

export const Link = ({ url, children }: { url: string; children: ReactNode }) => {
  const s = useStore();
  return (
    <a
      href={url}
      title={url}
      onClick={(e) => {
        e.preventDefault();
        void s.attempt(() => api.openUrl(url));
      }}
    >
      {children}
    </a>
  );
};
