import { useEffect, useState } from "react";
import { Check, CircleDashed, Download, Keyboard, RefreshCw, ShieldCheck, Trash2, TriangleAlert, Wrench } from "lucide-react";
import { api, type Foundation, type Installed, type SuspectCheck } from "../api";
import { Button, Get, Switch, useStore } from "../ui";
import { Remove } from "./Installed";
import { en, locale, t } from "../i18n";

const KEYS_DE: Record<string, string> = { Insert: "Einfg", Delete: "Entf", Home: "Pos1", End: "Ende", "Page Up": "Bild auf", "Page Down": "Bild ab", "Scroll Lock": "Rollen", Ctrl: "Strg", Shift: "Umschalt", Pause: "Pause", Space: "Leertaste", Backspace: "Rück", "Caps Lock": "Feststell", Print: "Druck" };
/** The name printed on the key, which differs on a German keyboard. */
export const keyLabel = (k: string) => (locale().startsWith("de") ? k.split("+").map((p) => KEYS_DE[p] ?? p).join("+") : k);

/** The menus a loader brings: which key opens each, and a switch for each. */
export function Menus({ f }: { f: Foundation }) {
  const s = useStore();
  const [busy, setBusy] = useState(false);
  if (!f.present || !f.menus.length) return null;
  const running = s.boot.runner?.running;
  return (
    <ul className="menus">
      {f.menus.map((m) => (
        <li key={m.name} className={m.enabled ? "" : "dim"}>
          <Keyboard size={15} aria-hidden />
          <span>
            <b>{t(m.name)}</b> {m.file ? (m.enabled ? t("opens with") : t("is off; would open with")) : m.enabled ? t("is on") : t("is off; would be on")} <kbd>{keyLabel(m.key)}</kbd>
            {!m.chosen && <small> {t("(default)")}</small>}
          </span>
          {!f.fixed && (m.file || f.id === "vicehook") && (
            <Switch
              on={m.enabled}
              disabled={busy || running || !f.enabled}
              label={m.enabled ? t("Turn off {name}", { name: t(m.name) }) : t("Turn on {name}", { name: t(m.name) })}
              onChange={async (on) => {
                setBusy(true);
                await s.attempt(async () => void (await (m.file ? api.toggleFile(m.file, on) : api.hookKeys(on, m.name))), on ? t("{name} is on", { name: t(m.name) }) : t("{name} is off", { name: t(m.name) }));
                await s.reload();
                setBusy(false);
              }}
            />
          )}
        </li>
      ))}
    </ul>
  );
}

/** Two things on one key, across both loaders. */
export function KeyClash({ list }: { list: Foundation[] }) {
  const on = list.filter((f) => f.present && f.enabled).flatMap((f) => f.menus.filter((m) => m.enabled));
  const twice = [...new Set(on.map((m) => m.key))].filter((k) => on.filter((m) => m.key === k).length > 1);
  if (!twice.length) return null;
  return (
    <p className="warn-text">
      {twice.map((k) => t("{names} share the key {key}. Change one of them in its own menu, or switch one off.", { names: on.filter((m) => m.key === k).map((m) => t(m.name)).join(", "), key: keyLabel(k) })).join(" ")}
    </p>
  );
}

const WHAT = { vise: en("loads plugins and scripts"), vicehook: en("loads .asi files in mods") };

/** VISE in Suspect, whose launcher installs, updates and switches it. */
export const BROUGHT = en("comes with Suspect, switched on its launcher's Mods page");
export const COMES = en("Suspect's launcher adds it when the game starts for the first time");

const CHECKS: Record<SuspectCheck["id"], string> = {
  other: en("{name} in Suspect's folder belongs to another mod loader, so VISE may not load. Remove that loader first."),
  gone: en("{name} is missing, so VISE loads no mods. An antivirus may have taken it. Install VISE again."),
  switch: en("The menu switch in Suspect's launcher is on again. Your VISE still works, but the launcher reports a VISE conflict at every start."),
  mixed: en("This is VISE {have}, not the one Suspect brings. The launcher reports a conflict and no longer looks after it. Let Palm manage it to settle that."),
  taken: en("Something, usually an antivirus, took {name} away at the last start, so the VISE menu is missing. The launcher's Mods page can put it back."),
  part: en("{name} is gone, so part of VISE does not load. An antivirus probably took it: Protection history in Windows Security shows that. Suspect's launcher puts it back at the next start, unless it is taken again."),
  conflict: en("Suspect's launcher does not recognise {name}, so it no longer looks after its VISE. Let Palm manage it to settle that."),
  off: en("VISE is off in Suspect's launcher, but these mods need it: {name}. Turn it on on the launcher's Mods page, or let Palm manage it."),
  old: en("{name} needs VISE {need} or newer. This is {have}. Get a newer VISE here."),
};

/** What Palm found when it looked at VISE in Suspect. */
export function Checks({ f }: { f: Foundation }) {
  const s = useStore();
  const [busy, setBusy] = useState(false);
  if (!f.checks) return null;
  if (!f.checks.length)
    return (
      <p className="soft safe checks">
        <ShieldCheck size={16} aria-hidden /> {t("Checked with Suspect: no problem found.")}
      </p>
    );
  const off = async () => {
    setBusy(true);
    await s.attempt(() => api.suspectKeepOff(), t("The launcher leaves your VISE alone again"));
    await s.reload();
    setBusy(false);
  };
  return (
    <ul className="problems checks">
      {f.checks.map((c) => (
        <li key={c.id + c.name}>
          <TriangleAlert size={15} aria-hidden />
          <span>{t(CHECKS[c.id], { name: c.name, have: c.have, need: c.need })}</span>
          {c.id === "switch" && (
            <Button kind="fix" icon={<Wrench size={15} />} disabled={busy || s.boot.runner?.running} onClick={() => void off()}>
              {t("Turn it off")}
            </Button>
          )}
        </li>
      ))}
    </ul>
  );
}

/** VISE comes with Suspect: put the author's own in its place, which Palm then manages. */
export function TakeOver({ f }: { f: Foundation }) {
  const s = useStore();
  return (
    <Button
      kind="fix"
      icon={<Wrench size={15} />}
      disabled={s.boot.runner?.running || !!s.jobs[f.uid]}
      title={t("Palm installs VISE from its author in place of the one Suspect brings, and then updates and switches it. You can go back at any time.")}
      onClick={() => s.install({ key: f.uid, name: f.name })}
    >
      {t("Let Palm manage it")}
    </Button>
  );
}

/** VISE and ViceHook in the current runner: what is there, and one click to install, update, manage or remove each.
 * Shown while setting Palm up and in Settings. A copy that is already there is never replaced without a click. */
export function Loaders() {
  const s = useStore();
  const [list, setList] = useState<Foundation[]>([]);
  const [busy, setBusy] = useState(false);
  const [removing, setRemoving] = useState<Installed | null>(null);
  useEffect(() => void api.foundations().then(setList, () => setList([])), [s.tick]);
  if (!s.boot.runner) return <p className="soft">{t("Set up a runner first.")}</p>;
  const running = s.boot.runner.running;
  const adopt = async (id: string) => {
    setBusy(true);
    await s.attempt(() => api.adoptBase(id), t("Palm now manages it"));
    await s.reload();
    setBusy(false);
  };
  return (
    <>
      <ul className="loaders">
        {list.map((f) => {
          const mod = s.installed.find((m) => m.record.id === f.record);
          const update = mod ? s.updates?.updates[mod.record.id] ?? s.updates?.kept?.[mod.record.id] : s.updates?.updates[`foundation:${f.id}`];
          const bridge = f.id === "vicehook" && f.viaVise;
          // VISE is there, but the file the runner loads it through is gone: it cannot be switched on.
          const broken = !f.fixed && f.id === "vise" && f.present && !f.files.some((p) => /xinput1_4\.dll/i.test(p));
          const state = !f.present
            ? bridge
              ? t("Not installed by itself. VISE brings a ViceHook bridge, so mods that need ViceHook still load.")
              : t("Not installed")
            : [
                f.version ?? (f.fixed ? "" : t("version unknown")),
                f.fixed ? t(f.files.length ? BROUGHT : COMES) : mod ? (mod.record.adopted ? t("managed by Palm") : t("installed by Palm")) : t("installed by hand"),
                broken ? t("Its loader file xinput1_4.dll is missing, so it cannot load") : !f.enabled && t("Turned off"),
                update && t("{version} available", { version: update.tag }),
              ]
                .filter(Boolean)
                .join(" · ");
          const stop = busy || running || !!s.jobs[f.uid];
          return (
            <li key={f.id}>
              <div className="row">
              {f.present ? <Check size={20} className="ok" aria-hidden /> : <CircleDashed size={20} aria-hidden />}
              <div className="who">
                <b>
                  {f.name} <small>{t(WHAT[f.id])}</small>
                </b>
                <small>{state}</small>
              </div>
              {f.fixed && !s.jobs[f.uid] ? (
                <TakeOver f={f} />
              ) : s.jobs[f.uid] || !f.present ? (
                <Get mod={{ uid: f.uid, name: f.name }} />
              ) : (
                <>
                  {broken && (
                    <Button kind="fix" icon={<Wrench size={15} />} disabled={stop} onClick={() => s.install({ key: f.uid, name: f.name })}>
                      {t("Repair")}
                    </Button>
                  )}
                  {update && (
                    <Button kind="main" icon={<Download size={15} />} disabled={stop} onClick={() => s.install({ key: f.uid, name: f.name })}>
                      {t("Update to {version}", { version: update.tag })}
                    </Button>
                  )}
                  {!mod && f.enabled && (
                    <Button kind="fix" icon={<Wrench size={15} />} disabled={stop} title={t("Palm then manages {name} like a mod it installed: with uninstall, backups and undo. No file is changed.", { name: f.name })} onClick={() => void adopt(f.id)}>
                      {t("Let Palm manage it")}
                    </Button>
                  )}
                  {mod && (
                    <Button kind="danger" icon={<Trash2 size={15} />} disabled={stop} onClick={() => setRemoving(mod)}>
                      {t("Uninstall")}
                    </Button>
                  )}
                  {!update && (
                    <button type="button" className="icon box" disabled={stop} aria-label={t("Install {name} again", { name: f.name })} title={t("Install {name} again", { name: f.name })} onClick={() => s.install({ key: f.uid, name: f.name })}>
                      <RefreshCw size={17} />
                    </button>
                  )}
                </>
              )}
              </div>
              <Checks f={f} />
              <Menus f={f} />
            </li>
          );
        })}
      </ul>
      <KeyClash list={list} />
      <p className="soft safe">
        <ShieldCheck size={16} aria-hidden /> {t("Palm takes only the author's own release and checks it before installing. It backs up what is there first, and you can undo the step in Settings.")}
      </p>
      {removing && <Remove mod={removing} onClose={() => setRemoving(null)} />}
    </>
  );
}
