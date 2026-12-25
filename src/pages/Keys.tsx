import { useEffect, useRef, useState } from "react";
import { Pencil } from "lucide-react";
import { api, VICEHOOK, type KeyUse, type ModKeys } from "../api";
import { Button, Head, Modal, Switch, useStore } from "../ui";
import { fields, setValue } from "../ini";
import { keyCode, keyText, codeName } from "../keyname";
import { Options } from "./Installed";
import { Keyboard, own } from "./Keyboard";
import { keyLabel } from "./Loaders";
import { StreamDeck } from "./StreamDeck";
import { t, tn, tr } from "../i18n";

const from = (k: KeyUse) =>
  k.file ? t("from {file}", { file: k.file }) : k.origin === "loader" ? t("menu of the loader") : k.origin === "runner" ? t("built into the runner") : t("from the description");

/** Xbox and PlayStation name of each button. Mods write the Xbox one. */
const PADS: Record<string, string> = { A: "✕", B: "○", X: "□", Y: "△", LB: "L1", RB: "R1", LT: "L2", RT: "R2", LS: "L3", RS: "R3", View: "Create", Menu: "Options", Up: "↑", Down: "↓", Left: "←", Right: "→" };
const onPlayStation = (key: string) => key.replace(/^Pad /, "").split("+").map((b) => PADS[b] ?? b).sort((a, b) => Number(/[↑↓←→]/.test(a)) - Number(/[↑↓←→]/.test(b))).join("+");
/** A button the way this file writes it: `DPAD_UP` where it does so, else `UP`. */
const padWord = (b: string, seen: string) => (/^(Up|Down|Left|Right)$/.test(b) ? (/dpad_/i.exec(seen)?.[0] ?? "") : "").toUpperCase() + b.toUpperCase();

/** Change one key in the mod's own settings file: press the new key, or type it. Only that line changes. */
function KeyEdit({ mod, use, onClose }: { mod: ModKeys; use: KeyUse; onClose: () => void }) {
  const s = useStore();
  const [was, setWas] = useState<string | null>(null);
  // The menu's own file calls the key that opens it `open`.
  const option = use.origin === "loader" ? "open" : use.action;
  const [value, setVal] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    api.readOptions(mod.record!, use.path!).then(
      (text) => {
        setWas(text);
        setVal(fields(text.replace(/\r\n/g, "\n")).find((f) => f.name === option)?.value ?? "");
      },
      (e) => setError(String(e)),
    );
  }, [mod.record, use.path, option]);
  const unix = was?.replace(/\r\n/g, "\n") ?? "";
  // Two sections may each have an option of this name; Palm cannot tell which one is meant, so it changes neither.
  const named = fields(unix).filter((f) => f.name === option);
  const field = named.length === 1 ? named[0] : undefined;
  // A file may keep the key as a number, 119 for F8. That number says nothing to people: they see the key.
  const coded = !use.pad && !!field && codeName(field.value) !== null;
  const shown = (v: string) => (use.pad ? null : codeName(v)) ?? v;
  const label = (v: string) => (coded ? keyLabel(shown(v)) : v);
  const save = async () => {
    setBusy(true);
    try {
      const now = setValue(unix, field!, value.trim());
      await api.writeOptions(mod.record!, use.path!, was!, was!.includes("\r\n") ? now.replace(/\n/g, "\r\n") : now);
      s.toast(t("{name} saved", { name: use.file ?? "" }));
      onClose();
      await s.reload();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t("Key for {option} in {name}", { option: use.action, name: mod.name })}
      onClose={onClose}
      locked={busy}
      dirty={!!field && value !== field.value}
      foot={
        <>
          <Button onClick={onClose} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button kind="main" busy={busy} disabled={!field || !value.trim() || value.trim() === field.value} onClick={save}>
            {t("Save")}
          </Button>
        </>
      }
    >
      {error && (
        <p className="bad-text" role="alert">
          {tr(error)}
        </p>
      )}
      {was !== null && !field && (
        <p className="bad-text">
          {named.length ? t("This file has several options of this name. Open Mod settings to change the right one.") : t("Palm no longer finds this option in the file. Open Mod settings instead.")}
        </p>
      )}
      {field && (
        <>
          <label className="field">
            {use.pad ? t("Choose the controller buttons to hold together") : coded ? t("Press the new key here") : t("Press the new key here, or type it")}
            <input
              autoFocus
              className="keybox"
              value={label(value)}
              readOnly={coded}
              spellCheck={false}
              onChange={(e) => setVal(e.target.value)}
              onKeyDown={(e) => {
                if (use.pad) return;
                // Editing keys and Escape keep their meaning; everything that names a key is taken as the key.
                if (["Backspace", "Tab", "Escape", "Enter", "ArrowLeft", "ArrowRight"].includes(e.key)) return;
                const key = keyText(e, field.value);
                if (!key) return;
                e.preventDefault();
                setVal(key);
              }}
            />
          </label>
          {use.pad && (
            <div className="padkeys" role="group" aria-label={t("Controller buttons")}>
              {Object.entries(PADS).map(([b, ps]) => {
                const word = padWord(b, `${field.hint} ${field.value}`);
                const held = value.split("+").map((v) => v.trim().toUpperCase()).filter((v) => v && v !== "NONE");
                const on = held.includes(word);
                return (
                  <button key={b} type="button" aria-pressed={on} onClick={() => setVal((on ? held.filter((v) => v !== word) : [...held, word]).join("+"))}>
                    <b>{b}</b> <small>{ps}</small>
                  </button>
                );
              })}
            </div>
          )}
          {field.hint && <p className="soft">{t("The file says: {hint}", { hint: field.hint })}</p>}
          <p className="soft">{t("Now: {value}. Palm writes the key the way this file already writes it and changes only this line. Most mods read it when the game starts.", { value: label(field.value) })}</p>
          {!use.pad && !/^\d+$/.test(field.value) && <p className="soft">{t("Hold Ctrl, Shift or Alt with the key for a combination such as Alt+F11. Not every mod reads combinations: its own notes say.")}</p>}
        </>
      )}
    </Modal>
  );
}

/** ViceHook's own keys have no line in its settings until one is chosen, so Palm writes it by name. */
const ofHook = (m: ModKeys, k: KeyUse) => m.uid === VICEHOOK && k.origin === "loader" && k.action !== "ViceMenu";
/** Saved by a mod's script, not a line in a settings file. */
const ofScript = (k: KeyUse) => k.origin === "settings" && !!k.path?.toLowerCase().endsWith(".json");
const why = (k: KeyUse) => (ofScript(k) ? t("Change this key in the mod's own menu in the game") : k.origin === "loader" ? t("Switch it at the loader under Your mods") : k.origin === "text" ? t("Palm finds this key only in the description. If it can be changed, then in the mod's own menu in the game.") : t("This key is built into the runner and cannot be changed"));
/** The runner's keys are the game's own controls; they are not switched off here. */
const canSwitch = (m: ModKeys, k: KeyUse) => k.can && !!m.record && m.uid !== "runner";
const canEdit = (k: KeyUse, m: ModKeys) => k.editable || ofHook(m, k);

function HookEdit({ use, onClose }: { use: KeyUse; onClose: () => void }) {
  const s = useStore();
  const [error, setError] = useState("");
  return (
    <Modal title={t("Key for {option} in {name}", { option: t(use.action), name: "ViceHook" })} onClose={onClose} foot={<Button onClick={onClose}>{t("Cancel")}</Button>}>
      {error && (
        <p className="bad-text" role="alert">
          {tr(error)}
        </p>
      )}
      <label className="field">
        {t("Press the new key here")}
        <input
          autoFocus
          readOnly
          className="keybox"
          value={keyLabel(use.key)}
          onKeyDown={(e) => {
            const key = keyCode(e);
            if (e.key === "Escape" || e.key === "Tab" || e.repeat || key === null) return;
            e.preventDefault();
            api.hookKey(use.action, key).then(
              () => {
                s.toast(t("{name} saved", { name: "ViceHook.ini" }));
                onClose();
                void s.reload();
              },
              (x) => setError(String(x)),
            );
          }}
        />
      </label>
      <p className="soft">{t("One key, without Ctrl, Shift or Alt. ViceHook reads it when the game starts. To switch it off, use its switch at ViceHook under Your mods.")}</p>
    </Modal>
  );
}

/** How many keys of one mod show before the rest is asked for. */
const MOST = 12;
/** The ones shown at first. Keys that work only in the mod's own menu wait behind "Show more". */
const first = (m: ModKeys) => m.keys.filter((k) => !k.inside).slice(0, MOST);
const showMore = (n: number) => tn(n, "Show 1 more key", "Show {n} more keys");

/** How one installed mod is called up in the game: its keys, for the mod's own page. */
export function ModUse({ uid }: { uid: string }) {
  const s = useStore();
  const [all, setAll] = useState<ModKeys[] | null>(null);
  useEffect(() => void api.keybindings().then(setAll, () => setAll(null)), [uid, s.tick]);
  if (!all) return null;
  const keys = all.find((m) => m.uid === uid)?.keys.filter((k) => k.key && !k.off && !k.inside).slice(0, MOST) ?? [];
  return (
    <section>
      <h3>{t("Use it in the game")}</h3>
      {keys.length ? (
        <ul className="keys-list">
          <li>
            <ul className="uses plain">
              {keys.map((k) => (
                <li key={k.key + k.action}>
                  <kbd>{keyLabel(k.key)}</kbd>
                  <span>{k.origin === "loader" ? t(k.action) : k.action}</span>
                </li>
              ))}
            </ul>
          </li>
        </ul>
      ) : (
        <p className="soft">{t("Palm found no key for this mod. Its description may say how to use it; some mods work without a key.")}</p>
      )}
      <Button kind="quiet" onClick={() => s.go("keys")}>
        {t("Key bindings")}
      </Button>
    </section>
  );
}

/** The keys two switched-on mods both state. A loader's menu that is off does not count. */
function clashes(all: ModKeys[]): { key: string; names: string[] }[] {
  const uses = all.filter((m) => m.on).flatMap((m) => [...new Set(m.keys.filter((k) => k.key && !k.off && !k.inside).map((k) => k.key))].map((key) => ({ key, name: m.name })));
  return [...new Set(uses.map((u) => u.key))].map((key) => ({ key, names: uses.filter((u) => u.key === key).map((u) => u.name) })).filter((c) => c.names.length > 1);
}

type Shown = { on: boolean; key: string };

/** Shows the same list in the game, through a small script Palm keeps in VISE's scripts folder. */
function InGame({ all, now, setNow }: { all: ModKeys[]; now: Shown | null; setNow: (now: Shown | null) => void }) {
  const s = useStore();
  const [asking, setAsking] = useState(false);
  if (!s.boot.runner) return null;
  const name = t("Show in the game");
  const change = (on?: boolean, key?: number) => void s.attempt(async () => (setNow(await api.keysInGame(on, key)), await s.reload()));
  const taken = now ? all.filter((m) => m.on && m.keys.some((k) => !k.off && !k.inside && k.key === now.key)).map((m) => m.name) : [];
  return (
    <div className="part keys-game">
      <div>
        <b>{name}</b>
        <small>
          {now
            ? t("Press {key} in the game to show or hide this list. The game shows this key once after it starts. Palm keeps it up to date while it is open and when you start the game from here.", { key: keyLabel(now.key) })
            : t("This needs VISE with its script part. Install VISE under Foundations first.")}
        </small>
        {now && taken.length > 0 && <small className="warn-text">{t("{key} is also used by {names}.", { key: keyLabel(now.key), names: taken.join(", ") })}</small>}
        {/^[A-Z0-9]$/.test(now?.key ?? "") && <small className="warn-text">{t("The game itself may use letters and digits.")}</small>}
      </div>
      {now && (
        <Button
          title={t("Change this key")}
          onClick={() => setAsking(!asking)}
          onBlur={() => setAsking(false)}
          onKeyDown={(e) => {
            if (!asking) return;
            e.preventDefault();
            // The key that opened this may still be held; Ctrl, Shift and Alt wait for the key they go with.
            const key = e.repeat ? null : keyCode(e);
            if (key === null) return;
            setAsking(false);
            if (key !== 0x1b) change(undefined, key);
          }}
        >
          {asking ? (
            t("Press a key, also with Ctrl, Shift or Alt")
          ) : (
            <>
              <kbd>{keyLabel(now.key)}</kbd> <Pencil size={15} aria-hidden />
            </>
          )}
        </Button>
      )}
      <Switch on={!!now?.on} disabled={!now} label={name} onChange={(v) => change(v)} />
    </div>
  );
}

/** The page: opened from the main menu, under Search. */
export function KeysPage() {
  return (
    <>
      <Head title={t("Key bindings")} text={t("Which key opens what, and keys two mods share.")} />
      <Keys />
    </>
  );
}

/** Which mod uses which key. Read from each installed mod, so a new mod shows up by itself. */
function Keys() {
  const s = useStore();
  const [all, setAll] = useState<ModKeys[] | null>(null);
  const [edit, setEdit] = useState<{ mod: ModKeys; use: KeyUse } | null>(null);
  const [file, setFile] = useState<{ mod: ModKeys; path: string } | null>(null);
  const [now, setNow] = useState<Shown | null>(null);
  useEffect(() => void api.keysInGame().then(setNow, () => setNow(null)), [s.tick]);
  // A mod that is the game's controls names a hundred keys; the first ones show until the rest is asked for.
  const [whole, setWhole] = useState<string[]>([]);
  const [withOff, setWithOff] = useState(false);
  // One switched here stays in the list until the page is left, so the switch does not vanish under the mouse.
  const [touched, setTouched] = useState<string[]>([]);
  const mark = (m: ModKeys, k: KeyUse) => `${m.uid}|${k.path}|${k.action}`;
  const clicks = useRef(0);
  const queue = useRef(Promise.resolve());
  const touch = (m: ModKeys, uses: KeyUse[]) => setTouched((was) => [...was, ...uses.map((k) => mark(m, k))]);
  // A mod's description comes from the catalogue, which Discover loads; here it is asked for when it is not there yet.
  useEffect(() => {
    if (!s.catalogue && !s.loading) void s.refreshCatalogue(false);
  }, [s.catalogue, s.loading]);
  useEffect(() => void api.keybindings().then(setAll, () => setAll([])), [s.tick, s.catalogue]);
  if (!all) return <p className="soft">{t("Reading the keys of your mods.")}</p>;
  // A key two switched-on mods state is the one thing worth pointing at.
  const shared = clashes(all);
  const twice = shared.map((c) => c.key);
  const running = s.boot.runner?.running;
  // What is switched off does nothing in the game, so it shows only when asked for.
  const active = all.filter((m) => m.on).map((m) => ({ ...m, keys: m.keys.filter((k) => !k.off || touched.includes(mark(m, k))) })).filter((m) => m.keys.length || m.idleFile);
  const count = (list: ModKeys[]) => list.reduce((n, m) => n + m.keys.length, 0);
  const idle = count(all) - count(active);
  const list = withOff ? all : active;
  // The keyboard and the Stream Deck know keys only, not controller buttons or an empty option.
  const pressable = all.map((m) => ({ ...m, keys: m.keys.filter((k) => k.key && !k.pad) }));
  // The switch moves at once and the file is written behind it, one click after the other. Then the list
  // is read again: it says what the files really hold, also when a change failed.
  const flip = (m: ModKeys, uses: KeyUse[], on: boolean, write: () => Promise<void>) => {
    const mine = uses.map((k) => mark(m, k));
    touch(m, uses);
    setAll((was) => was && was.map((x) => (x.uid !== m.uid ? x : { ...x, keys: x.keys.map((k) => (mine.includes(mark(x, k)) ? { ...k, off: !on, back: true } : k)) })));
    const turn = ++clicks.current;
    queue.current = queue.current.then(async () => {
      await s.attempt(write);
      const now = turn === clicks.current ? await api.keybindings().catch(() => null) : null;
      if (now && turn === clicks.current) setAll(now);
    });
  };
  const turn = (m: ModKeys, uses: KeyUse[], on: boolean) => flip(m, uses, on, () => api.switchKeys(m.record!, uses, on));
  const loose = (m: ModKeys) => m.keys.filter((k) => canSwitch(m, k) && !k.off && !k.inside);
  return (
    <>
      <InGame all={all} now={now} setNow={setNow} />
      <section className="part">
      <h2>{t("All keys")}</h2>
      <p className="soft">{t("Palm reads keys from each mod's settings file, from the menus VISE and ViceHook bring, and from what a mod's description says. A key that is fixed inside a mod and named nowhere stays unknown.")}</p>
      {twice.length > 0 && (
        <section>
          <h3>{t("On one key")}</h3>
          {shared.map((c) => (
            <p key={c.key} className="warn-text">
              {t("{key}: {names}", { key: keyLabel(c.key), names: c.names.join(", ") })}
            </p>
          ))}
        </section>
      )}
      <p className="soft">{t("The switch takes a key or controller button away from a mod; the rest of the mod keeps working. Palm remembers it for switching it on again. It counts from the next start of the game.")}</p>
      {running && <p className="soft">{t("Close the game to change keys.")}</p>}
      {idle > 0 && (
        <Button onClick={() => setWithOff(!withOff)}>{withOff ? t("Hide keys that are switched off") : tn(idle, "Show 1 key that is switched off", "Show {n} keys that are switched off")}</Button>
      )}
      {list.length ? (
        <ul className="keys-list">
          {list.map((m) => (
            <li key={m.uid} className={m.on ? "" : "dim"}>
              <div className="who">
                <button type="button" onClick={() => (m.uid === "runner" ? s.go("runners") : m.uid.startsWith("game:") ? s.go("installed", "game") : s.openMod(m.uid))}>
                  {m.name}
                </button>
                {!m.on && <small> {t("off")}</small>}
                {m.on && loose(m).length > 1 && (
                  <button type="button" className="all-off" disabled={running} onClick={() => turn(m, loose(m), false)}>
                    {t("Switch all off")}
                  </button>
                )}
                {m.idleFile && (
                  <small className="idle">
                    {t("Keyboard and mouse controls are off, so the keys in {file} do nothing.", { file: m.idleFile.replace(/^.*[\\/]/, "") })}{" "}
                    <button type="button" className="src-link" title={m.idleFile} onClick={() => setFile({ mod: m, path: m.idleFile! })}>
                      {t("Open {file}", { file: m.idleFile.replace(/^.*[\\/]/, "") })}
                    </button>
                  </small>
                )}
              </div>
              <ul className="uses">
                {(whole.includes(m.uid) ? m.keys : first(m)).map((k) => (
                  <li key={k.key + k.action} className={`${m.on && !k.off && !k.inside && twice.includes(k.key) ? "clash" : ""} ${k.off || k.inside ? "dim" : ""}`}>
                    <kbd>{k.key ? keyLabel(k.key) : k.off ? "–" : "?"}</kbd>
                    <span>
                      {k.origin === "loader" || k.origin === "runner" ? t(k.action) : k.action}
                      {!k.key && !k.off && ` (${t("empty: the mod may use its own default")})`}
                      {k.pad && k.key && <span className="ps"> · PlayStation: {onPlayStation(k.key)}</span>}
                      {k.off ? ` (${t("off")})` : k.inside && ` (${t("only inside the mod")})`}
                    </span>
                    {k.path && m.record ? (
                      <button type="button" className="src-link" title={k.path} onClick={() => setFile({ mod: m, path: k.path! })}>
                        {from(k)}
                      </button>
                    ) : k.origin === "text" ? (
                      <button type="button" className="src-link" title={t("Open the mod's description")} onClick={() => s.openMod(m.uid)}>
                        {from(k)}
                      </button>
                    ) : (
                      <small>{from(k)}</small>
                    )}
                    <button
                      type="button"
                      className="icon"
                      style={k.origin === "text" ? { visibility: "hidden" } : undefined}
                      disabled={!canEdit(k, m) || running}
                      title={canEdit(k, m) ? t("Change this key") : ofScript(k) ? why(k) : k.origin === "loader" ? t("Change this key in the menu itself") : k.origin === "runner" ? t("This key is built into the runner and cannot be changed") : m.uid === "runner" ? t("Change this key in the runner's own launcher") : t("Palm found this key in the description, not in a settings file, so it cannot change it")}
                      aria-label={t("Change the key for {option}", { option: k.action })}
                      onClick={() => setEdit({ mod: m, use: k })}
                    >
                      <Pencil size={15} />
                    </button>
                    {canSwitch(m, k) ? (
                      // Palm does not know a key that was already off when it came: then it asks for one.
                      <Switch on={!k.off} disabled={running} label={t("{option} in {name}", { option: k.action, name: m.name })} onChange={(on) => (on && !k.back ? setEdit({ mod: m, use: k }) : turn(m, [k], on))} />
                    ) : ofHook(m, k) ? (
                      <Switch on={!k.off} disabled={running} label={t("{option} in {name}", { option: t(k.action), name: m.name })} onChange={(on) => flip(m, [k], on, () => api.hookKeys(on, k.action))} />
                    ) : (
                      <i className="no-switch" title={why(k)}>
                        {k.origin === "runner" ? t("fixed") : k.origin === "text" || ofScript(k) ? t("only in game") : ""}
                      </i>
                    )}
                  </li>
                ))}
                {m.keys.length > first(m).length && (
                  <li>
                    <button type="button" className="src-link" aria-expanded={whole.includes(m.uid)} onClick={() => setWhole(whole.includes(m.uid) ? whole.filter((u) => u !== m.uid) : [...whole, m.uid])}>
                      {whole.includes(m.uid) ? t("Show fewer keys") : showMore(m.keys.length - first(m).length)}
                    </button>
                  </li>
                )}
              </ul>
            </li>
          ))}
        </ul>
      ) : (
        !all.length && <p className="soft">{t("No installed mod names a key.")}</p>
      )}
      </section>
      <Keyboard all={[...pressable, ...own(now)]} shared={twice} canEdit={(k, m) => canEdit(k, m) && !running} onEdit={(mod, use) => setEdit({ mod, use })} />
      <StreamDeck all={[...pressable, ...own(now)]} />
      {edit && (ofHook(edit.mod, edit.use) ? <HookEdit use={edit.use} onClose={() => setEdit(null)} /> : <KeyEdit mod={edit.mod} use={edit.use} onClose={() => setEdit(null)} />)}
      {file && (
        <Options
          id={file.mod.record!}
          name={file.mod.name}
          paths={[file.path]}
          onClose={() => {
            setFile(null);
            void s.reload();
          }}
        />
      )}
    </>
  );
}
