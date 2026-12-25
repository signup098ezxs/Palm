import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ArrowRight, Compass, Clock, Download, ExternalLink, FolderOpen, Gamepad2, Hourglass, Layers, Play, RefreshCw } from "lucide-react";
import { ago, api, isProgram, lasted, VICEHOOK, VISE, type Crash, type Played, type Settings, type Spot } from "../api";
import { Button, gameMoved, playLabel, Restart, SourceMark, Switch, useStore } from "../ui";
import logo from "../logo.svg";
import { byMod, Sets } from "./Installed";
import { GoneNote } from "./Gone";
import { MoveNote } from "./Move";
import { COLOURS } from "./Settings";
import { locale, t, tn, tr } from "../i18n";

/** The last session and how far the latest save is. Only what is known; nothing is estimated. */
function LastPlayed() {
  const s = useStore();
  const [p, setP] = useState<Played | null>(null);
  useEffect(() => {
    const read = () => void api.lastPlayed().then(setP, () => setP(null));
    read();
    const timer = setInterval(read, 60_000);
    const off = listen("played", () => void s.reload().then(read));
    return () => {
      clearInterval(timer);
      void off.then((f) => f());
    };
  }, [s.tick, s.reload]);
  // Mods put there by hand load too, though Palm does not manage them: one entry each, true when it loads.
  const [byHand, setByHand] = useState<boolean[] | null>(null);
  useEffect(
    () =>
      void Promise.all([api.modFiles(), api.foundations()]).then(
        ([files, bases]) =>
          setByHand([
            ...byMod(files.filter((f) => !f.owner)).map((g) => g.some((f) => f.enabled) && g.every((f) => f.active || !f.enabled)),
            ...bases.filter((b) => b.present && !b.fixed && !b.record && !b.viaVise).map((b) => b.enabled),
          ]),
        () => setByHand(null),
      ),
    [s.tick],
  );
  if (!p) return null;
  const { save } = p;
  const { runner } = s.boot;
  const all = [...s.installed.map((i) => i.active), ...(byHand ?? [])];
  // Loaded by the runner Palm manages, which leaves out a mod that is on but does not load.
  const loaded = runner && (
    <div>
      <dt>
        <Layers size={15} aria-hidden /> {t("Mods loaded")}
      </dt>
      <dd>
        <button type="button" title={t("Your mods")} onClick={() => s.go("installed")}>
          {byHand ? t("{on} of {all}", { on: all.filter(Boolean).length, all: all.length }) : t("Unknown")}
        </button>
      </dd>
      <small>{t("in {name}", { name: tr(runner.name) })}</small>
      {!!byHand?.length && <small>{t("{n} put there by hand", { n: byHand.length })}</small>}
    </div>
  );
  if (!p.at && !save)
    return (
      <div className="last none">
        <Gamepad2 size={22} aria-hidden />
        <p>
          <b>{t("Your last session will show here")}</b>
          {t("Play GTA VI and save once. Palm then shows when you played, for how long and how far you are.")}
        </p>
        {loaded && <dl>{loaded}</dl>}
      </div>
    );
  const time = (sec: number, o: Intl.DateTimeFormatOptions) => new Date(sec * 1000).toLocaleString(locale(), { hour: "numeric", minute: "2-digit", ...o });
  const span = p.start && p.at ? lasted((p.running ? Date.now() / 1000 : (p.seen ?? p.at)) - p.start) : null;
  const percent = save?.progress == null ? null : Math.floor(save.progress);
  const unknown = <span className="soft">{t("Not recorded")}</span>;
  return (
    <div className="last" role="group" aria-label={t("Your last session")}>
      <div className="last-progress">
        <strong>{percent != null ? t("Your progress is {n}%", { n: percent }) : save ? t("Palm could not read your progress") : t("No save found yet")}</strong>
        {percent != null && (
          <div className="meter" aria-hidden>
            <i style={{ width: `${percent}%` }} />
          </div>
        )}
        {save && <small title={save.name}>{t("Latest save: {name}", { name: save.name })}</small>}
      </div>
      <dl>
        <div>
          <dt>
            <Clock size={15} aria-hidden /> {t("Last played")}
          </dt>
          <dd>{p.running ? <span className="lit">{t("Playing now")}</span> : p.at ? ago(p.at) : unknown}</dd>
          {p.running && p.start ? <small>{t("Since {time}", { time: time(p.start, {}) })}</small> : p.at && <small>{time(p.at, { day: "numeric", month: "short" })}</small>}
        </div>
        <div>
          <dt>
            <Gamepad2 size={15} aria-hidden /> {t("Launcher")}
          </dt>
          <dd>{p.runner ? tr(p.runner) : unknown}</dd>
        </div>
        <div>
          <dt>
            <Hourglass size={15} aria-hidden /> {t("Play time")}
          </dt>
          <dd>{span ?? unknown}</dd>
          {span && (p.running ? <small>{t("so far")}</small> : p.seen ? <small>{t("seen by Palm until {time}", { time: time(p.seen, { day: "numeric", month: "short" }) })}</small> : p.atLeast && <small>{t("at least, Palm was closed at the end")}</small>)}
        </div>
        {loaded}
      </dl>
    </div>
  );
}

/** Vodka's own crash report, read for names of mods. Being named is a hint, not proof. */
function CrashNote() {
  const s = useStore();
  const [c, setC] = useState<Crash | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => void api.lastCrash().then(setC, () => setC(null)), [s.tick]);
  if (!c) return null;
  const others = c.strangers;
  const left = others.filter(([, beside]) => beside).map(([n]) => n);
  const pick = c.named[0] ?? (c.incomplete || others.length ? null : c.newest);
  const dismiss = () => s.attempt(async () => s.setBoot(await api.saveSettings({ ...s.boot.settings, seenCrash: c.at })));
  return (
    <div className="note bad">
      <p>
        <b>{t("The game crashed {when}.", { when: ago(c.at) })}</b>{" "}
        {c.incomplete && !others.length && !c.named.length && `${t("Code 0x80000003 usually means that a game file is missing or incomplete, such as appdata0.rpf. Check that your game files were copied completely.")} `}
        {c.named.length
          ? t("Its crash report mentions {names}. That is a hint, not proof.", { names: c.named.map((n) => n.name).join(", ") })
          : others.length
            ? t("Its crash report mentions {names}, which is not among your mods now. It may belong to a mod you have removed since. That is a hint, not proof.", { names: others.map(([n]) => n).join(", ") })
            : pick
            ? t("Its crash report names none of your mods. The last one you changed before it was {name}.", { name: pick.name })
            : t("Its crash report names none of your mods.")}
        {pick && !pick.on ? ` ${t("{name} is off now.", { name: pick.name })}` : ""}
        {left.length > 0 && ` ${t("Still in your runner's folder, so it may still load: {names}.", { names: left.join(", ") })}`}
        {c.incomplete && (others.length > 0 || c.named.length > 0) && ` ${t("If it crashes again without that mod, check that your game files were copied completely: code 0x80000003 can also mean a missing or incomplete game file, such as appdata0.rpf.")}`}
      </p>
      <div className="row">
        {pick?.id && pick.on && (
          <Button
            busy={busy}
            disabled={s.boot.runner?.running}
            onClick={async () => {
              setBusy(true);
              await s.attempt(() => api.setEnabled(pick.id!, false), t("{name} is off", { name: pick.name }));
              await s.reload();
              setBusy(false);
            }}
          >
            {t("Turn it off")}
          </Button>
        )}
        <Button onClick={() => s.report({ category: "crash", title: t("The game crashed") })}>{t("Report this problem")}</Button>
        <Button kind="quiet" onClick={() => void dismiss().then(() => setC(null))}>
          {t("Dismiss")}
        </Button>
      </div>
    </div>
  );
}

export function Home() {
  const s = useStore();
  const { runner, notice, settings, targets } = s.boot;
  const [switching, setSwitching] = useState("");
  const on = s.installed.filter((i) => (i.state === "on" || i.state === "fixed") && !isProgram(i.record)).length;
  // VISE or ViceHook put there by hand has no record, but its update counts all the same.
  const updates = [
    ...s.installed.filter((i) => s.updates?.updates[i.record.id]).map((i) => ({ key: i.record.info.uid, name: i.record.info.name })),
    ...(s.updates?.updates["foundation:vise"] ? [{ key: VISE, name: "VISE" }] : []),
    ...(s.updates?.updates["foundation:vicehook"] ? [{ key: VICEHOOK, name: "ViceHook" }] : []),
  ].filter((m) => !s.jobs[m.key]);
  // The loaders update on their own button, unless the user wants them in Update all.
  const bulk = updates.filter((m) => !settings.loadersByHand || (m.key !== VISE && m.key !== VICEHOOK));
  const trouble = s.installed.filter((i) => i.state !== "off" && i.health.verdict === "red");
  const careful = s.installed.filter((i) => i.state !== "off" && i.health.verdict !== "green").length;
  const moved = s.installed.filter(gameMoved);
  const [spots, setSpots] = useState<Spot[]>([]);
  useEffect(() => void api.placeCheck().then(setSpots, () => setSpots([])), [s.tick]);
  const working = s.items.filter((i) => i.state === "active" || i.state === "queued").length;
  const save = (p: Partial<Settings>) => void s.attempt(async () => s.setBoot(await api.saveSettings({ ...settings, ...p })));
  const swap = async (exe: string, name: string) => {
    setSwitching(exe);
    await s.useRunner(exe);
    s.toast(t("Palm now manages {name}", { name }));
    setSwitching("");
  };
  const busy = !!switching || !!runner?.running;

  return (
    <div className="home">
      <section className="hero glass">
        <div className="scene" aria-hidden>
          <div className="sky" />
          <div className="sun" />
          <svg className="palm" viewBox="20 22 116 106" fill="currentColor">
            <path d="M66 126Q80 96 75 60H82Q90 98 80 126Z" />
            <path d="M78 60Q54 36 24 56Q54 50 78 66Z" />
            <path d="M78 60Q102 36 132 56Q102 50 78 66Z" />
            <path d="M78 60Q50 56 38 90Q58 68 80 67Z" />
            <path d="M78 60Q106 56 118 90Q98 68 76 67Z" />
            <path d="M78 62Q68 28 40 26Q62 40 76 66Z" />
            <path d="M78 62Q88 28 116 26Q94 40 80 66Z" />
          </svg>
          <div className="sea" />
        </div>
        <div className="hero-text">
          <span className="eyebrow">
            <img src={logo} alt="" width={20} height={20} />
            {runner ? t("Managing {name}", { name: runner.name }) : "Palm Mod Manager"}
          </span>
          <h1>{s.boot.userName ? t("Welcome, {name}", { name: s.boot.userName }) : t("Welcome")}</h1>
          <p>
            {!runner
              ? t("Set up Shadder, LMB or Suspect to start installing mods.")
              : runner.running
                ? t("{name} is running. Close the game to change your mods.", { name: runner.name })
                : s.installed.length
                  ? tn(on, "1 mod on, ready for the next time you play.", "{n} mods on, ready for the next time you play.")
                  : t("Pick a mod in Discover and press Install.")}
          </p>
          <div className="row">
            {runner && !runner.custom && (
              <Button kind="main" icon={<Play size={16} fill="currentColor" />} busy={s.starting} disabled={runner.running} onClick={s.playGame}>
                {playLabel(s.boot)}
              </Button>
            )}
            <Button kind={runner ? "plain" : "main"} onClick={() => s.go(runner ? "discover" : "runners")}>
              {runner ? t("Discover mods") : t("Set up a runner")}
            </Button>
          </div>
        </div>
        <LastPlayed />
      </section>

      <div className="go" role="group" aria-label={t("Go to")}>
        <button type="button" onClick={() => s.go("discover")}>
          <Compass size={18} aria-hidden /> {t("Discover")}
        </button>
        <button type="button" onClick={() => s.go("installed")}>
          <Layers size={18} aria-hidden /> {t("Your mods")}
          {updates.length > 0 && <i aria-label={tn(updates.length, "1 update ready", "{n} updates ready")}>{updates.length}</i>}
        </button>
        <button type="button" onClick={() => s.go("downloads")}>
          <Download size={18} aria-hidden /> {t("Downloads")}
          {working > 0 && <i aria-label={t("{n} in progress", { n: working })}>{working}</i>}
        </button>
        <button type="button" disabled={!runner} onClick={() => runner && void s.attempt(() => api.reveal(runner.nativeDir))}>
          <FolderOpen size={18} aria-hidden /> {t("Mods folder")}
        </button>
      </div>

      {notice && (
        <div className="note">
          <p>{tr(notice)}</p>
          <Button kind="quiet" onClick={() => void api.dismissNotice().then(s.reload)}>
            {t("Dismiss")}
          </Button>
        </div>
      )}
      <MoveNote />
      <CrashNote />
      <GoneNote />
      {moved.length > 0 && (
        <div className="note">
          <p>
            <b>{t("Your game is now version {version}.", { version: s.boot.gameBuild ?? "" })}</b>{" "}
            {tn(moved.length, "1 mod was last used with another version and may crash. Check for updates first.", "{n} mods were last used with another version and may crash. Check for updates first.")}
          </p>
          <div className="row">
            <Button onClick={() => void s.checkUpdates()}>{t("Check for updates")}</Button>
            <Button onClick={() => s.go("installed", "attention")}>{t("Show")}</Button>
            <Button kind="quiet" onClick={() => void s.attempt(() => api.stillWorks(moved.map((i) => i.record.id)), t("Noted")).then(s.reload)}>
              {t("All still work")}
            </Button>
          </div>
        </div>
      )}
      {spots.length > 0 && (
        <div className="note">
          <p>{tn(spots.length, "Palm found 1 file in the wrong place, or loading twice.", "Palm found {n} files in the wrong place, or loading twice.")}</p>
          <Button onClick={() => s.go("installed", "folders")}>{t("Show")}</Button>
        </div>
      )}
      {trouble.length > 0 && (
        <div className="note bad">
          <p>{t("{names} cannot run as it is now.", { names: trouble.map((i) => i.record.info.name).join(", ") })}</p>
          <Button onClick={() => s.go("installed", "attention")}>{t("See why")}</Button>
        </div>
      )}

      <div className="controls">
        <section className="panel ctl-runner" aria-labelledby="ctl-runner">
          <div className="bar">
            <h2 id="ctl-runner">{t("Runner")}</h2>
            <Button kind="quiet" onClick={() => s.go("runners")}>
              {t("Manage")} <ArrowRight size={15} />
            </Button>
          </div>
          {targets.length ? (
            <div className="seg" role="group" aria-label={t("Runner Palm manages")}>
              {targets.map((x) => (
                <button
                  key={x.exe}
                  type="button"
                  aria-pressed={x.current}
                  disabled={busy || x.current || !!x.error}
                  title={x.error ? tr(x.error) : x.exe}
                  onClick={() => void swap(x.exe, x.name)}
                >
                  <span className={`dot ${x.error ? "bad" : x.running ? "warn" : x.current ? "ok" : ""}`} />
                  <span>
                    <b>{`${tr(x.name)} ${x.version ?? ""}`.trim()}</b>
                    <small className="num">{switching === x.exe ? t("Switching…") : tn(x.mods, "1 mod", "{n} mods")}</small>
                  </span>
                </button>
              ))}
            </div>
          ) : (
            <Button kind="main" onClick={() => s.go("runners")}>
              {t("Set up a runner")}
            </Button>
          )}
        </section>

        <section className="panel ctl-mods" aria-labelledby="ctl-mods">
          <div className="bar">
            <h2 id="ctl-mods">
              {t("Mods")} <small className="num">{s.installed.length ? t("{on} of {all} on", { on, all: s.installed.length }) : t("none yet")}</small>
            </h2>
            <Button kind="quiet" onClick={() => s.go("installed", careful ? "attention" : "all")}>
              {careful ? t("{n} to check", { n: careful }) : t("Your mods")} <ArrowRight size={15} />
            </Button>
          </div>
          {runner ? <Sets brief /> : <p className="soft">{t("Set up a runner first.")}</p>}
        </section>

        <section className="panel ctl-updates" aria-labelledby="ctl-updates">
          <div className="bar">
            <h2 id="ctl-updates">{t("Updates")}</h2>
          </div>
          <p className={updates.length ? "lit" : "soft"}>
            {updates.length ? tn(updates.length, "1 update ready", "{n} updates ready") : s.updates ? t("Your mods are up to date") : t("Not checked yet")}
          </p>
          <div className="row">
            {bulk.length > 0 && (
              <Button
                kind="main"
                icon={<Download size={15} />}
                disabled={runner?.running}
                onClick={() => bulk.forEach((m) => s.install(m))}
              >
                {bulk.length > 1 ? t("Update all ({n})", { n: bulk.length }) : t("Update")}
              </Button>
            )}
            <Button icon={<RefreshCw size={15} />} disabled={!s.installed.length} onClick={() => void s.checkUpdates()}>
              {t("Check now")}
            </Button>
          </div>
        </section>

        <section className="panel ctl-settings" aria-labelledby="ctl-settings">
          <div className="bar">
            <h2 id="ctl-settings">{t("Quick settings")}</h2>
            <Button kind="quiet" onClick={() => s.go("settings")}>
              {t("All settings")} <ArrowRight size={15} />
            </Button>
          </div>
          <div className="toggles">
            {(
              [
                ["sounds", t("Interface sounds")],
                ["reduceMotion", t("Reduce motion")],
                ["refreshOnStart", t("Check for updates at start")],
              ] as const
            ).map(([k, name]) => (
              <label key={k} className="toggle">
                <span>{name}</span>
                <Switch on={settings[k]} label={name} onChange={(v) => save({ [k]: v })} />
              </label>
            ))}
            <div className="toggle">
              <span>{t("Colours")}</span>
              <div className="chips" role="group" aria-label={t("Colours")}>
                {COLOURS.map(([id, name]) => (
                  <button key={id} type="button" className="swatch" data-accent={id} aria-pressed={settings.accent === id} onClick={() => save({ accent: id })}>
                    {t(name)}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </section>

        <section className="panel ctl-sources" aria-labelledby="ctl-sources">
          <div className="bar">
            <h2 id="ctl-sources">{t("Where the mods come from")}</h2>
            <Button kind="quiet" onClick={() => s.go("settings", "sources")}>
              {t("Choose sources")} <ArrowRight size={15} />
            </Button>
          </div>
          <div className="sites">
            {s.boot.sources.map((x) => {
              const used = x.optional ? settings.sourcesOn.includes(x.id) : !settings.sourcesOff.includes(x.id);
              const n = s.catalogue?.mods.filter((m) => m.source === x.id).length ?? 0;
              return (
                <button key={x.id} type="button" className={used ? "" : "off"} title={x.home} onClick={() => void s.attempt(() => api.openUrl(x.home))}>
                  <SourceMark id={x.id} />
                  <span>
                    <b>{x.name}</b>
                    <small className="num">{used ? tn(n, "1 mod", "{n} mods") : t("Turned off")}</small>
                  </span>
                  <ExternalLink size={15} aria-hidden />
                </button>
              );
            })}
          </div>
        </section>
      </div>
      <Restart />
    </div>
  );
}
