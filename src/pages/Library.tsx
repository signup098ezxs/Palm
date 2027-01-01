import { useEffect, useState, type ReactNode } from "react";
import { ArrowUpCircle, Boxes, Bug, Check, ChevronDown, Copy, Download, ExternalLink, FolderOpen, FolderSearch, Gamepad2, Layers, LayoutGrid, List, Package, RefreshCw, Search, Share2, SlidersHorizontal, Trash2, TriangleAlert, Wrench, X } from "lucide-react";
import { api, CATEGORIES, day, isProgram, pickMod, programs, SOURCES, VICEHOOK, VISE, type Foundation, type Installed, type Loose, type ModInfo, type Spot } from "../api";
import { Art, Button, Category, Empty, Findings, gameMoved, Get, Head, Modal, Switch, Tabs, useStore, Run, RunList, verdictText, wordNow } from "../ui";
import { GameMods } from "./GameMods";
import { GoneNote } from "./Gone";
import { again } from "../install";
import { Hunt } from "./Hunt";
import { Base, Keep, LinkTo, Note, Options, Own, Places, Remove, Sets, Unmanaged, WhatsNew } from "./Installed";
import { ModUse } from "./Keys";
import { KeyClash } from "./Loaders";
import { Share } from "./Share";
import { Transfer } from "./Transfer";
import { en, t, tn, tr } from "../i18n";
import { named, said } from "../modtext";

const NEEDS: Record<string, string> = { vise: "VISE", vicehook: "ViceHook", "scripthook-vi": "ScriptHook VI" };
const SORTS: Record<string, string> = { name: en("Name"), changed: en("Last changed"), type: en("Type of mod"), attention: en("Problems first") };
const VERDICT = { red: 0, yellow: 1, green: 2 };
const TABS = ["all", "enabled", "disabled", "updates"];
const TOOLS = ["tools", "sets", "hunt", "loaders", "folders", "game", "share", "copy"];
/** Tiles, or a list whose rows unfold. Kept across starts, like the view of Discover. */
const VIEWS = [
  ["tiles", en("Tiles"), LayoutGrid],
  ["rows", en("List"), List],
] as const;
const VIEW_KEY = "palm.installed.view";
/** Set while Foundations is folded: what already asked for attention then. Anything new unfolds it. */
const FOLD_KEY = "palm.installed.foundations";
// Kept while the app runs.
const kept = { sort: "name", tab: "all" };

const typeOf = (m: Installed) => t(CATEGORIES[m.record.info.category] ?? "Other");
const isVise = (m: Installed) => m.record.info.uid === VISE || m.record.framework === "vise";
const asks = (m: Installed) => m.health.verdict !== "green";

/** Whether the mod's files are switched on. Whether the runner loads them is `active`, which the backend reads from the disk. */
function useSwitch(mod: Installed) {
  const s = useStore();
  const [busy, setBusy] = useState(false);
  const [needy, setNeedy] = useState<string[]>([]);
  const { record: r, state } = mod;
  const vise = isVise(mod) && s.boot.runner?.vise;
  const on = vise ? vise.enabled : state !== "off";
  const run = async (v: boolean) => {
    setNeedy([]);
    setBusy(true);
    await s.attempt(() => (vise ? api.toggleVise(v) : api.setEnabled(r.id, v)));
    await s.reload();
    setBusy(false);
  };
  const flip = async (v: boolean) => {
    // Turning a loader off stops every mod that needs it, so those are named first.
    const base = !v && r.framework ? (await api.foundations().catch(() => [])).find((f) => f.record === r.id) : undefined;
    if (base?.neededBy.length) setNeedy(base.neededBy);
    else await run(v);
  };
  const can = !!vise || (state !== "fixed" && state !== "damaged");
  return {
    on,
    can,
    control: can && (
      <Switch on={on} disabled={busy || s.boot.runner?.running} label={on ? t("Turn off {name}", { name: r.info.name }) : t("Turn on {name}", { name: r.info.name })} onChange={(v) => void flip(v)} />
    ),
    confirm: needy.length > 0 && (
      <Modal
        title={t("Turn off {name}?", { name: r.info.name })}
        onClose={() => setNeedy([])}
        foot={
          <>
            <Button onClick={() => setNeedy([])}>{t("Cancel")}</Button>
            <Button kind="danger" onClick={() => void run(false)}>
              {t("Turn off anyway")}
            </Button>
          </>
        }
      >
        <p>{t("These mods need {name} and stop working until you turn it back on:", { name: r.info.name })}</p>
        <ul className="paths">
          {needy.map((n) => (
            <li key={n}>{n}</li>
          ))}
        </ul>
      </Modal>
    ),
  };
}

/** The listed mods an own mod may be: Palm looks for a listing by its name. */
function useMatches({ record: r }: Installed) {
  const s = useStore();
  const own = r.info.source === "file";
  const [matches, setMatches] = useState<ModInfo[]>([]);
  useEffect(() => {
    // Once it is linked it is no longer an own mod, and the offer goes with that.
    if (own) void api.ownMatches(r.id).then(setMatches, () => setMatches([]));
    else setMatches([]);
  }, [own, r.id, s.catalogue]);
  return matches;
}

/** The mod's own page and its settings, one click away on a tile or row. */
function Quick({ mod }: { mod: Installed }) {
  const s = useStore();
  const { record: r, options } = mod;
  const [editing, setEditing] = useState(false);
  const page = r.info.repoUrl || r.info.page;
  return (
    <span className="quick">
      {page && (
        <button type="button" className="icon box" title={t("Original page")} aria-label={t("Original page of {name}", { name: r.info.name })} onClick={() => void s.attempt(() => api.openUrl(page))}>
          <ExternalLink size={16} />
        </button>
      )}
      {options.length > 0 && (
        <button type="button" className="icon box" title={t("Mod settings")} aria-label={t("Settings of {name}", { name: r.info.name })} onClick={() => setEditing(true)}>
          <SlidersHorizontal size={16} />
        </button>
      )}
      {editing && <Options id={r.id} name={r.info.name} paths={options} onClose={() => setEditing(false)} />}
    </span>
  );
}

/** What Palm found about a mod, in words. */
function Problems({ mod, open, onOpen }: { mod: Installed; open?: boolean; onOpen: () => void }) {
  return (
    <button type="button" className={`health as-btn ${mod.health.verdict}`} aria-expanded={open} title={open ? t("Hide what Palm found") : t("Show what Palm found")} onClick={onOpen}>
      <TriangleAlert size={14} aria-hidden /> {verdictText(mod.health)}
    </button>
  );
}

/** What waits for the user on a tile or row: an update, a problem, a listing that fits. */
function Flags({ mod, on, open, update = true, onOpen }: { mod: Installed; on: boolean; open?: boolean; update?: boolean; onOpen: () => void }) {
  const s = useStore();
  const { record: r } = mod;
  const matches = useMatches(mod);
  const fresh = update && !s.jobs[r.info.uid] ? (s.updates?.updates[r.id] ?? s.updates?.kept?.[r.id]) : undefined;
  const trouble = on && asks(mod);
  if (!fresh && !trouble && !matches.length) return null;
  return (
    <div className="flags">
      {fresh && (
        <button type="button" className="pill" disabled={s.boot.runner?.running} title={t("Update {name}", { name: r.info.name })} onClick={() => s.install({ key: r.info.uid, name: r.info.name })}>
          <ArrowUpCircle size={13} aria-hidden /> {t("Update: {version}", { version: fresh.tag })}
        </button>
      )}
      {trouble && <Problems mod={mod} open={open} onOpen={onOpen} />}
      {matches.length > 0 && (
        <button type="button" className="health as-btn found" aria-expanded={open} title={t("Palm lists a mod by this name. Open to link them.")} onClick={onOpen}>
          <Wrench size={14} aria-hidden /> {t("Mod recognised")}
        </button>
      )}
    </div>
  );
}

/** The installed version and the author. A listed mod whose version nobody knows says so. */
const about = ({ record: r }: Installed) =>
  [r.version ?? (r.info.repo ? t("version unknown") : ""), r.info.author || (r.info.source === "file" ? t("Own mod") : t("Unknown author"))].filter(Boolean).join(" · ");

/** Enabled only when the runner loads it. One that is switched on but not loaded says so. */
function Status({ mod, on }: { mod: Installed; on: boolean }) {
  const [look, word] = isProgram(mod.record) ? ["", t("Program")] : mod.active ? ["on", t("Enabled")] : on ? ["idle", t("Not loading")] : ["", t("Disabled")];
  return (
    <span className={`mod-status ${look}`} title={on && mod.idle ? tr(mod.idle) : undefined}>
      {word}
    </span>
  );
}

function Tile({ mod, update, onOpen }: { mod: Installed; update: boolean; onOpen: () => void }) {
  const s = useStore();
  const { record: r } = mod;
  const sw = useSwitch(mod);
  return (
    <article className={`card own ${mod.active ? "" : "dim"}`}>
      <Art mod={r.info} />
      <div className="info">
        <div className="top">
          <Category id={r.info.category} />
          <Quick mod={mod} />
        </div>
        <h3>
          <button type="button" title={r.info.name} onClick={onOpen}>
            {named(r.info)}
          </button>
        </h3>
        <small className="author" title={about(mod)}>
          {about(mod)}
        </small>
        <Flags mod={mod} on={sw.on} update={!update} onOpen={onOpen} />
        <div className="by">
          {/* The progress takes the whole line: beside the status and the runner it would be cut off. */}
          {s.jobs[r.info.uid] ? (
            <Get mod={r.info} />
          ) : (
            <>
              <Status mod={mod} on={sw.on} />
              {!s.boot.runner?.custom && <Run word={wordNow(mod)} />}
              {update ? (
                <Button kind="main" disabled={s.boot.runner?.running} onClick={() => s.install({ key: r.info.uid, name: r.info.name })}>
                  {t("Update")}
                </Button>
              ) : (
                sw.control
              )}
            </>
          )}
        </div>
      </div>
      {sw.confirm}
    </article>
  );
}

/** One mod in the list view. It unfolds in place. */
function Row({ mod }: { mod: Installed }) {
  const s = useStore();
  const [open, setOpen] = useState(false);
  const [removing, setRemoving] = useState(false);
  const { record: r } = mod;
  const sw = useSwitch(mod);
  const flip = () => setOpen(!open);
  const note = s.boot.settings.notes[r.info.uid];
  const more = [about(mod), r.selfBuilt ? t("Changed or self-built") : r.keep && t("Version kept")];
  return (
    <li className={`mod ${open ? "open" : ""} ${sw.on ? "" : "dim"} ${s.updates?.updates[r.id] ? "has-update" : ""}`}>
      <div className="line">
        <button type="button" className="art-btn" title={t("Details of {name}", { name: r.info.name })} aria-label={t("Details of {name}", { name: r.info.name })} onClick={r.info.repo ? () => s.openMod(r.info.uid) : flip}>
          <Art mod={r.info} size="row" />
        </button>
        <div className="who">
          <b>{named(r.info)}</b>
          <small>{more.filter(Boolean).join(" · ")}</small>
          {note && <small className="mine">{note}</small>}
        </div>
        {!s.boot.runner?.custom && <Run word={wordNow(mod)} />}
        <Flags mod={mod} on={sw.on} open={open} onOpen={flip} />
        {s.jobs[r.info.uid] && <Get mod={r.info} />}
        {(!sw.on || !mod.active || !sw.can) && <Status mod={mod} on={sw.on} />}
        <WhatsNew of={mod.record} />
        <Quick mod={mod} />
        {sw.control}
        <button type="button" className="icon" aria-expanded={open} aria-label={t("Details of {name}", { name: r.info.name })} onClick={flip}>
          <ChevronDown size={18} />
        </button>
      </div>
      {open && (
        <div className="more">
          <Inside row mod={mod} sw={sw} />
          <Button kind="danger" icon={<Trash2 size={15} />} disabled={s.boot.runner?.running} onClick={() => setRemoving(true)}>
            {t("Uninstall")}
          </Button>
        </div>
      )}
      {sw.confirm}
      {removing && <Remove mod={mod} onClose={() => setRemoving(false)} />}
    </li>
  );
}

/** Everything about one mod: what people look for first, the rest under Advanced. */
function Inside({ mod, sw, row }: { mod: Installed; sw: ReturnType<typeof useSwitch>; row?: boolean }) {
  const s = useStore();
  const { record: r, health, state } = mod;
  const own = r.info.source === "file";
  const matches = useMatches(mod);
  const running = s.boot.runner?.running;
  const fresh = s.updates?.updates[r.id] ?? s.updates?.kept?.[r.id];
  const page = r.info.page || r.info.repoUrl;
  const open = (f: () => Promise<unknown>) => void s.attempt(f);
  const problems = health.findings.filter((f) => f.level === "block" || f.level === "warn");
  const notes = health.findings.filter((f) => f.level === "unknown");
  const listed = (id: string) => s.catalogue?.mods.find((m) => m.uid === `gta6mods:${id}` || m.uid === `gta6modsfr:${id}` || m.uid.endsWith(`/${id}`));
  const needs = r.needs
    .filter((n) => !n.startsWith("file:") && !n.startsWith("program:"))
    .map((n) => (n.startsWith("mod:") ? (listed(n.slice(4))?.name ?? n.slice(4)) : (NEEDS[n] ?? n)));
  const missing = problems.filter((f) => f.fix === "mods").flatMap((f) => f.mods).map(listed).filter((m) => !!m);
  const stillWorks = gameMoved(mod) && (
    <Button icon={<Check size={15} />} onClick={() => void s.attempt(() => api.stillWorks([r.id]), t("Noted")).then(s.reload)}>
      {t("It still works")}
    </Button>
  );
  const moved = problems.some((f) => f.fix === "seen");
  const exes = programs(r);
  // Only a mod with such folders, and one Palm can get again, has parts to choose.
  const parts = !r.framework && (r.leftOut.length > 0 || r.files.some((f) => /[\\/](stream|textures)[\\/][^\\/]+[\\/]/i.test(f.path))) ? again(mod, s.items) : null;
  const folder = r.files[0]?.path.replace(/[\\/][^\\/]+$/, "");
  return (
    <>
      {/* A row has its switch in the line above and only says why it does not load. */}
      {!(row && mod.active) && !isProgram(r) && (
        <div className="state">
          <div>
            <Status mod={mod} on={sw.on} />
            <p className="soft">
              {mod.active
                ? state === "fixed"
                  ? t("It has no switch: it is active while it is installed.")
                  : state === "partly"
                    ? t("Part of it is switched off.")
                    : s.boot.runner?.custom
                      ? t("Its files are in place and switched on in your folder.")
                      : t("{name} loads it when the game starts.", { name: s.boot.runner?.name ?? "" })
                : sw.on
                  ? t("It is switched on, but it does not load: {why}.", { why: tr(mod.idle) })
                  : t("It stays installed and does nothing until you turn it on.")}
            </p>
          </div>
          {!row && sw.control}
        </div>
      )}
      {exes.length > 0 && (
        <div className="state">
          <div>
            <p className="soft">
              {isProgram(r)
                ? t("This mod is a program. It only works once you start it. Palm never does that.")
                : t("This mod comes with its own program. Palm updates it with the mod, but never starts it.")}
            </p>
          </div>
          <Button icon={<FolderOpen size={15} />} onClick={() => open(() => api.reveal(exes[0]))}>
            {t("Show program")}
          </Button>
        </div>
      )}
      {fresh && (
        <div className="state update">
          <div>
            <b>{t("Version {version} is out", { version: fresh.tag })}</b>
            <p className="soft">{t("You have {version}.", { version: r.version ?? t("an unknown version") })}</p>
          </div>
          <WhatsNew of={mod.record} />
          {s.jobs[r.info.uid] ? (
            <Get mod={r.info} />
          ) : (
            <Button kind="main" icon={<Download size={15} />} disabled={running} onClick={() => s.install({ key: r.info.uid, name: r.info.name })}>
              {t("Update")}
            </Button>
          )}
        </div>
      )}
      {sw.on && problems.length > 0 && (
        <>
          <Findings list={problems} />
          <div className="row">
            {problems.some((f) => f.fix === "vise") && <Get mod={{ uid: VISE, name: "VISE" }} />}
            {problems.some((f) => f.fix === "vicehook") && <Get mod={{ uid: VICEHOOK, name: "ViceHook" }} />}
            {missing.map((m) => (
              <Button key={m.uid} icon={<Download size={15} />} disabled={!!s.jobs[m.uid]} onClick={() => s.install({ key: m.uid, name: m.name })}>
                {t("Get {name}", { name: m.name })}
              </Button>
            ))}
            {problems.some((f) => f.fix === "again") && again(mod, s.items) && (
              <Button kind="main" icon={<Download size={15} />} disabled={running || !!s.jobs[r.info.uid]} onClick={() => s.putBack([mod])}>
                {t("Reinstall")}
              </Button>
            )}
            {moved && stillWorks}
          </div>
        </>
      )}
      {matches.length > 0 && <Own rec={r} matches={matches} />}
      {own && <LinkTo rec={r} />}
      {r.info.summary && <p>{said(r.info).summary}</p>}
      <ModUse uid={r.info.uid} />
      <dl className="facts">
        <dt>{t("Version")}</dt>
        <dd>{r.version ?? t("unknown")}</dd>
        <dt>{t("Author")}</dt>
        <dd>{r.info.author || t("unknown")}</dd>
        <dt>{t("Source")}</dt>
        <dd>
          {page ? (
            <button type="button" className="src-link" onClick={() => open(() => api.openUrl(page))}>
              {t(SOURCES[r.info.source] ?? r.info.source)} <ExternalLink size={13} aria-hidden />
            </button>
          ) : own ? (
            t("A file from this PC")
          ) : (
            t(SOURCES[r.info.source] ?? r.info.source)
          )}
        </dd>
        <dt>{t("Dependencies")}</dt>
        <dd>{needs.join(", ") || t("None known")}</dd>
        <dt>{t("Installed")}</dt>
        <dd>
          {day(r.installedAt)}
          {r.adopted ? `, ${t("installed by hand")}` : ""}
        </dd>
        <dt>{t("Type of mod")}</dt>
        <dd>{typeOf(mod)}</dd>
      </dl>
      <h3>{t("Works on your runner?")}</h3>
      <RunList words={mod.runners} />
      <Note uid={r.info.uid} name={r.info.name} />
      <details>
        <summary>{t("Advanced")}</summary>
        <div className="advanced">
          <div className="row">
            {r.info.repo && <Button onClick={() => s.openMod(r.info.uid)}>{t("Full page")}</Button>}
            {folder && (
              <Button icon={<FolderOpen size={15} />} onClick={() => open(() => api.reveal(folder))}>
                {t("Open folder")}
              </Button>
            )}
            {parts && (
              <Button disabled={running || !!s.jobs[r.info.uid]} onClick={() => s.install({ ...parts, parts: true })}>
                {t("Choose parts")}
              </Button>
            )}
          </div>
          {r.adopted && <p className="soft">{t("This was already in your mods folder. Palm tracks this one file, but not any extra files the mod may use.")}</p>}
          {own && !matches.length && <Own rec={r} matches={matches} />}
          <Keep rec={r} />
          <h3>{tn(r.files.length, "1 file", "{n} files")}</h3>
          {r.files.some((f) => f.game) && <p className="soft">{t("Some are in your game folder. They stay replaced until you uninstall this mod.")}</p>}
          <ul className="paths">
            {r.files.map((f) => (
              <li key={f.path}>
                {f.path}
                {f.backup ? ` ${t("(original kept)")}` : ""}
              </li>
            ))}
          </ul>
          {notes.length > 0 && (
            <>
              <h3>{t("Notes")}</h3>
              <Findings list={notes} />
              {!moved && stillWorks}
            </>
          )}
        </div>
      </details>
    </>
  );
}

/** One mod in a panel along the right edge, opened from its tile. */
function Panel({ mod, onClose }: { mod: Installed; onClose: () => void }) {
  const s = useStore();
  const { record: r, options } = mod;
  const sw = useSwitch(mod);
  const [editing, setEditing] = useState(false);
  const [removing, setRemoving] = useState(false);
  return (
    <Modal
      side
      glass
      title={named(r.info)}
      onClose={onClose}
      foot={
        <>
          <Button kind="danger" icon={<Trash2 size={15} />} disabled={s.boot.runner?.running} onClick={() => setRemoving(true)}>
            {t("Uninstall")}
          </Button>
          {options.length > 0 && (
            <Button icon={<SlidersHorizontal size={15} />} onClick={() => setEditing(true)}>
              {t("Mod settings")}
            </Button>
          )}
        </>
      }
    >
      <Art mod={r.info} size="large" />
      <Inside mod={mod} sw={sw} />
      {sw.confirm}
      {editing && <Options id={r.id} name={r.info.name} paths={options} onClose={() => setEditing(false)} />}
      {removing && <Remove mod={mod} onClose={() => setRemoving(false)} />}
    </Modal>
  );
}

export function Library() {
  const s = useStore();
  const [shown, setShown] = useState("");
  const [busy, setBusy] = useState(false);
  const [q, setQ] = useState("");
  const [type, setType] = useState("");
  const [sort, setSort] = useState(kept.sort);
  const [loose, setLoose] = useState<Loose[]>([]);
  const [bases, setBases] = useState<Foundation[]>([]);
  const [spots, setSpots] = useState<Spot[]>([]);
  const [folded, setFolded] = useState<string[] | null>(() => localStorage.getItem(FOLD_KEY)?.split("\n") ?? null);
  const [look, setLook] = useState(localStorage.getItem(VIEW_KEY) === "rows" ? "rows" : "tiles");
  useEffect(() => void api.placeCheck().then(setSpots, () => setSpots([])), [s.tick]);
  useEffect(() => void api.modFiles().then((f) => setLoose(f.filter((x) => !x.owner)), () => setLoose([])), [s.tick]);
  useEffect(() => void api.foundations().then(setBases, () => setBases([])), [s.tick]);
  // An own mod may be a listed one. Finding that out needs the catalogue, which Discover loads; here it is asked for.
  const anyOwn = s.installed.some((m) => m.record.info.source === "file");
  useEffect(() => {
    if (anyOwn && !s.catalogue && !s.loading) void s.refreshCatalogue(false);
  }, [anyOwn, s.catalogue, s.loading]);

  // One name says what the page shows: a tab, a tool open over it, or "attention", all mods with problems first.
  const asked = s.views.installed ?? "all";
  const tool = TOOLS.includes(asked) ? asked : "";
  const view = TABS.includes(asked) ? asked : tool ? kept.tab : "all";
  const order = asked === "attention" ? "attention" : sort;
  [kept.tab, kept.sort] = [view, sort];
  const show = (v: string) => s.setView("installed", v);
  const back = () => show(view);

  const update = (m: Installed) => !!(s.updates?.updates[m.record.id] ?? s.updates?.kept?.[m.record.id]);
  const baseUpdates = bases.filter((f) => f.present && !f.record && s.updates?.updates[`foundation:${f.id}`]);
  const tabs: Record<string, Installed[]> = {
    all: s.installed,
    enabled: s.installed.filter((m) => m.active),
    disabled: s.installed.filter((m) => !m.active),
    updates: s.installed.filter(update),
  };
  // By name: a few kinds share the name Other.
  const types = [...new Set(s.installed.map(typeOf))].sort((a, b) => a.localeCompare(b));
  const kind = types.includes(type) ? type : "";
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const text = (m: Installed) => [m.record.info.name, said(m.record.info).name, m.record.info.author, typeOf(m), s.boot.settings.notes[m.record.info.uid]].join(" ").toLowerCase();
  const by: Record<string, (a: Installed, b: Installed) => number> = {
    name: () => 0,
    changed: (a, b) => b.record.updatedAt.localeCompare(a.record.updatedAt),
    type: (a, b) => typeOf(a).localeCompare(typeOf(b)),
    attention: (a, b) => VERDICT[a.health.verdict] - VERDICT[b.health.verdict],
  };
  // VISE and ViceHook carry most other mods, so they stand above the list, not in it. A search or a type looks through everything.
  const top = view === "all" && !words.length && !kind && !!s.boot.runner && !s.boot.runner.custom;
  const grounds = bases.filter((f) => f.present || f.neededBy.length > 0 || f.id === "vise");
  const news = grounds.flatMap((f) => {
    const m = s.installed.find((x) => x.record.id === f.record);
    const up = m ? s.updates?.updates[m.record.id] ?? s.updates?.kept?.[m.record.id] : s.updates?.updates[`foundation:${f.id}`];
    return [f.present && up && `${f.id} ${up.tag}`, m && f.enabled && asks(m) && `${f.id} ${m.health.verdict}`, !f.present && f.neededBy.length > 0 && `${f.id} missing`].filter((x): x is string => !!x);
  });
  const unfolded = !folded || news.some((x) => !folded.includes(x));
  const fold = () => {
    if (unfolded) localStorage.setItem(FOLD_KEY, news.join("\n"));
    else localStorage.removeItem(FOLD_KEY);
    setFolded(unfolded ? news : null);
  };
  const list = tabs[view]
    .filter((m) => !top || !grounds.some((f) => f.record === m.record.id))
    .filter((m) => (!kind || typeOf(m) === kind) && words.every((w) => text(m).includes(w)))
    .sort((a, b) => by[order](a, b) || a.record.info.name.localeCompare(b.record.info.name));
  const waiting = s.installed.filter((m) => s.updates?.updates[m.record.id] && !s.jobs[m.record.info.uid] && !(s.boot.settings.loadersByHand && m.record.framework));
  const picked = s.installed.find((m) => m.record.id === shown);
  const strays = spots.length + loose.length;
  // A mod Palm recognises still loads in the game, so it shows in every look and in a search, not only as a count.
  const byHand = view === "all" && !kind ? loose.filter((f) => (f.known || words.length || (top && look === "rows")) && words.every((w) => `${f.known?.name ?? ""} ${f.name}`.toLowerCase().includes(w))) : [];
  const uncounted = strays - byHand.length;
  const none: Record<string, [string, string]> = {
    enabled: [t("No mods are enabled"), t("Turn a mod on and it shows up here once your runner loads it.")],
    disabled: [t("No mods are disabled"), t("Mods you turn off wait here until you want them back.")],
    updates: [t("No updates waiting"), t("Press Check for updates to ask again.")],
  };
  const fromFile = async () => {
    const p = await pickMod();
    if (p) s.install({ key: p, name: p.replace(/^.*[\\/]/, ""), from: { file: p } });
  };
  const other = s.boot.targets.length > 2 ? t("Copy to another runner") : t("Copy to {name}", { name: s.boot.targets.find((x) => !x.current)?.name ?? "" });
  const tools: [id: string, name: string, about: string, icon: ReactNode, count?: number][] = [
    ["sets", t("Mod sets"), t("Switch a whole selection of mods at once."), <Layers size={18} />],
    ["hunt", t("Find a crashing mod"), t("Palm finds the mod that crashes the game with you."), <Bug size={18} />],
    ["loaders", t("Loaders"), t("VISE and ViceHook, which other mods run on."), <Boxes size={18} />, baseUpdates.length],
    ["folders", t("Files in your folders"), t("Mods put there by hand and files in the wrong place."), <FolderSearch size={18} />, strays],
    ["game", t("In the game's folder"), t("Mods with their own installer, such as graphics add-ons."), <Gamepad2 size={18} />],
    ["share", t("Share list"), t("Your mods as a list for a friend."), <Share2 size={18} />],
    ...(s.boot.targets.length > 1 ? [["copy", other, t("Take your mods along to another runner."), <Copy size={18} />] as [string, string, string, ReactNode]] : []),
  ];
  const foundations = (
    <>
      <ul className="mods">
        {grounds.map((f) => {
          const m = s.installed.find((x) => x.record.id === f.record);
          return <Base key={f.id} f={f} flag={m && f.enabled && asks(m) && <Problems mod={m} onOpen={() => setShown(m.record.id)} />} />;
        })}
      </ul>
      <KeyClash list={bases} />
    </>
  );
  return (
    <>
      <Head
        title={t("Your mods")}
        text={
          s.boot.runner?.running
            ? t("{name} is running. Close the game to change your mods.", { name: s.boot.runner.name })
            : s.boot.targets.length > 1 && s.boot.runner
              ? t("Mods in {name}. Switch runner at the bottom left.", { name: s.boot.runner.name })
              : undefined
        }
      >
        {Object.keys(s.jobs).some((k) => k.includes(":\\")) && <small>{t("Installing your file")}</small>}
        <Button icon={<Package size={16} />} onClick={() => void fromFile()}>
          {t("Install from file")}
        </Button>
        <Button icon={<Wrench size={16} />} onClick={() => show("tools")}>
          {t("Tools")}
        </Button>
      </Head>
      <Tabs
        label={t("Show")}
        value={view}
        onChange={show}
        items={[
          ["all", t("All mods"), tabs.all.length],
          ["enabled", t("Enabled"), tabs.enabled.length],
          ["disabled", t("Disabled"), tabs.disabled.length],
          ["updates", t("Updates"), tabs.updates.length + baseUpdates.length],
        ]}
      />
      {s.installed.length > 0 && (
        <div className="tools slim">
          <label className="search">
            <Search size={17} aria-hidden />
            <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Search your mods")} aria-label={t("Search installed mods")} />
            {q && (
              <button type="button" className="icon" aria-label={t("Clear search")} onClick={() => setQ("")}>
                <X size={16} />
              </button>
            )}
          </label>
          {types.length > 1 && (
            <select value={kind} onChange={(e) => setType(e.target.value)} aria-label={t("Type of mod")}>
              <option value="">{t("All types")}</option>
              {types.map((c) => (
                <option key={c} value={c}>
                  {c}
                </option>
              ))}
            </select>
          )}
          <select
            value={order}
            aria-label={t("Sort by")}
            onChange={(e) => {
              setSort(e.target.value);
              back();
            }}
          >
            {Object.entries(SORTS).map(([id, name]) => (
              <option key={id} value={id}>
                {t(name)}
              </option>
            ))}
          </select>
          <div className="views" role="group" aria-label={t("View")}>
            {VIEWS.map(([id, name, Icon]) => (
              <button
                key={id}
                type="button"
                aria-pressed={look === id}
                aria-label={t(name)}
                title={t(name)}
                onClick={() => {
                  localStorage.setItem(VIEW_KEY, id);
                  setLook(id);
                }}
              >
                <Icon size={18} />
              </button>
            ))}
          </div>
        </div>
      )}
      <GoneNote />
      <div key={view} className="page-swap">
        {view === "updates" && (
          <div className="row">
            <Button
              icon={<RefreshCw size={16} />}
              busy={busy}
              disabled={!s.installed.length && !bases.some((f) => f.present)}
              onClick={async () => {
                setBusy(true);
                await s.checkUpdates();
                setBusy(false);
              }}
            >
              {t("Check for updates")}
            </Button>
            {waiting.length > 1 && (
              <Button kind="main" icon={<Download size={16} />} disabled={s.boot.runner?.running} onClick={() => waiting.forEach((m) => s.install({ key: m.record.info.uid, name: m.record.info.name }))}>
                {t("Update all ({n})", { n: waiting.length })}
              </Button>
            )}
          </div>
        )}
        {view === "updates" && baseUpdates.length > 0 && (
          <ul className="mods">
            {baseUpdates.map((f) => (
              <Base key={f.id} f={f} />
            ))}
          </ul>
        )}
        {top && look === "rows" && <Places list={spots} />}
        {top && grounds.length > 0 && (
          <section className="grounds">
            <h2>
              <button type="button" aria-expanded={unfolded} onClick={fold}>
                <ChevronDown size={18} aria-hidden /> {t("Foundations")}
                {!unfolded && <small>{grounds.filter((f) => f.present).map((f) => `${f.name} ${f.version ?? ""}`.trim()).join(" · ")}</small>}
              </button>
            </h2>
            {unfolded && foundations}
          </section>
        )}
        {top && look === "rows" && <Sets />}
        <Unmanaged list={byHand} />
        {view === "all" && uncounted > 0 && !words.length && !kind && !(top && look === "rows") && (
          <button type="button" className="strays" onClick={() => show("folders")}>
            <FolderSearch size={16} aria-hidden /> {tn(uncounted, "1 file in your mod folders is not managed by Palm yet", "{n} files in your mod folders are not managed by Palm yet")}
          </button>
        )}
        {list.length > 0 && look === "rows" ? (
          <ul className="mods">
            {list.map((m) => (
              <Row key={m.record.id} mod={m} />
            ))}
          </ul>
        ) : list.length > 0 ? (
          <div className="grid">
            {list.map((m) => (
              <Tile key={m.record.id} mod={m} update={view === "updates"} onOpen={() => setShown(m.record.id)} />
            ))}
          </div>
        ) : byHand.length ? null : tabs[view].length && !top ? (
          <Empty title={t("No mods match")} text={t("Try fewer words, another type or another tab.")}>
            <Button
              onClick={() => {
                setQ("");
                setType("");
              }}
            >
              {t("Clear search")}
            </Button>
          </Empty>
        ) : view !== "all" ? (
          !(view === "updates" && baseUpdates.length) && <Empty title={none[view][0]} text={none[view][1]} />
        ) : (
          <Empty title={t("Nothing installed yet")} text={t("Mods you install appear here, where you can switch them off or remove them. You can also drop a mod file on this window.")}>
            <Button kind="main" onClick={() => s.go("discover")}>
              {t("Discover mods")}
            </Button>
          </Empty>
        )}
      </div>
      {picked && <Panel key={picked.record.id} mod={picked} onClose={() => setShown("")} />}
      {tool === "share" ? (
        <Share onClose={back} />
      ) : tool === "hunt" ? (
        <Hunt onClose={back} />
      ) : tool === "copy" ? (
        <Transfer onClose={back} />
      ) : (
        tool && (
          <Modal key={tool} glass wide={tool !== "tools"} title={tools.find(([id]) => id === tool)?.[1] ?? t("Tools")} onClose={back}>
            {tool === "tools" && (
              <ul className="toolbox">
                {tools.map(([id, name, about, icon, count]) => (
                  <li key={id}>
                    <button type="button" onClick={() => show(id)}>
                      {icon}
                      <span>
                        <b>{name}</b>
                        <small>{about}</small>
                      </span>
                      {!!count && <i>{count}</i>}
                    </button>
                  </li>
                ))}
              </ul>
            )}
            {tool === "sets" && <Sets />}
            {tool === "loaders" && foundations}
            {tool === "folders" &&
              (strays ? (
                <>
                  <Places list={spots} />
                  <Unmanaged list={loose} />
                </>
              ) : (
                <Empty title={t("Everything is in its place")} text={t("Palm manages every mod file in your folders.")} />
              ))}
            {tool === "game" && <GameMods />}
          </Modal>
        )
      )}
    </>
  );
}
