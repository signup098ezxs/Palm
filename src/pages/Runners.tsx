import { useState } from "react";
import { ChevronDown, Copy, FolderOpen, TriangleAlert } from "lucide-react";
import { api, pickFolder, pickRunner, type RunnerTarget } from "../api";
import { Button, Head, Tabs, useStore } from "../ui";
import { Saves } from "./Saves";
import { Transfer } from "./Transfer";
import { isVodka, VodkaNote } from "./Vodka";
import { en, t, tn, tr } from "../i18n";

/** The runners Palm officially supports and how to recognise each one's exe. Vodka is discontinued: its two
 * slots, stable and test build, show only while filled, among the custom runners. `test` undefined: one slot for every build.
 * No `file`: a folder of the user's own. */
const KINDS: [name: string, file: RegExp | null, hint: string, test?: boolean][] = [
  ["Vodka", /[\\/]vodka[^\\/]*\.exe$/i, en("Choose vodka.exe itself, not its launcher."), false],
  ["Vodka", /[\\/]vodka[^\\/]*\.exe$/i, en("For Vodka's test builds, such as release candidates. Choose vodka.exe in the test build's folder. Its mods stay apart from the stable Vodka's."), true],
  ["Shadder", /[\\/]shadder[^\\/]*engine[^\\/]*\.exe$/i, en("Choose the engine exe inside Shadder's engine folder, not Shadder.exe.")],
  ["LMB", /[\\/]bin[\\/]larp[^\\/]*\.exe$/i, en("larp-more-better. Choose larp-launcher.exe, or larp.exe in the bin folder beside it.")],
  // Its launcher or its engine: Palm finds the one from the other.
  ["Suspect", /[\\/]victory-suspect[^\\/]*\.exe$/i, en("Victory Suspect. Choose its launcher, VIctory-Suspect-Launcher.exe. Palm then finds the engine by itself and follows its updates.")],
  // The name the app gives a custom mod folder.
  ["Custom folder", null, en("For a runner Palm does not support. Palm copies mod files here, backs up what they replace, and can uninstall them. It cannot start the game, read saves or check mods here.")],
];
const base = (name: string) => name.replace(/ test$| \(not found\)$/, "");

/** Folders as one compact list: label, path, and a button to open it. */
function Paths({ rows }: { rows: [label: string, path: string | null][] }) {
  const s = useStore();
  return (
    <dl className="paths">
      {rows.map(([label, path]) => (
        <div key={label}>
          <dt>{t(label)}</dt>
          <dd className="path" title={path ?? undefined}>
            {path ?? t("Not found yet")}
          </dd>
          {path ? (
            <button className="icon" aria-label={t("Open {name}", { name: t(label) })} title={t("Open")} onClick={() => void s.attempt(() => api.reveal(path))}>
              <FolderOpen size={15} />
            </button>
          ) : (
            <span />
          )}
        </div>
      ))}
    </dl>
  );
}

/** Things wrong with a runner, each on its own line. */
function Problems({ t }: { t: RunnerTarget }) {
  const list = [t.error, ...t.warnings].filter(Boolean) as string[];
  if (!list.length) return null;
  return (
    <ul className="problems" role="alert">
      {list.map((w) => (
        <li key={w}>
          <TriangleAlert size={15} aria-hidden />
          {tr(w)}
        </li>
      ))}
    </ul>
  );
}

type Slot = (typeof KINDS)[number];

/** Finding or choosing the program or folder of a slot, and what may follow. */
function useSetUp([name, file, hint, test]: Slot, target: RunnerTarget | undefined, onCopy: (from: string, to: string) => void) {
  const s = useStore();
  const [busy, setBusy] = useState(false);
  const kind = test ? `${name} test` : tr(name);
  const add = async (path: string | null) => {
    if (!path) return;
    if (file && !file.test(path)) return s.toast(t(hint), true);
    let now = path;
    let vodka: RunnerTarget | undefined;
    const ok = await s.attempt(async () => {
      const boot = await api.addTarget(path, test);
      // Suspect is chosen by its launcher and listed by its engine.
      if (name === "Suspect") now = boot.targets.find((x) => base(x.name) === name)?.exe ?? path;
      s.setBoot(boot);
      // A chosen folder with Vodka in it is set up as Vodka.
      const inside = !file && boot.targets.find((x) => isVodka(x.exe) && x.dir?.toLowerCase() === path.toLowerCase().replace(/[\\/]+$/, ""));
      if (inside) {
        now = inside.exe;
        vodka = inside;
      }
    });
    if (ok) s.toast(t("{name} set up", { name: vodka ? tr(vodka.name) : kind }));
    await s.reload();
    const was = vodka && s.boot.targets.find((x) => x.name === vodka!.name);
    if (was && was.exe.toLowerCase() !== now.toLowerCase() && was.mods > 0 && !was.error) return onCopy(was.exe, now);
    // The new one replaces the old in the list, so offer its mods now, while Palm still knows where it was.
    if (ok && file && target && target.exe.toLowerCase() !== now.toLowerCase() && target.mods > 0 && !target.error) onCopy(target.exe, now);
  };
  const choose = async () => add(await (file ? pickRunner() : pickFolder(t("Choose the folder to install mods into"))));
  /** Look on this PC first, and ask only when nothing turns up. */
  const setUp = async () => {
    if (!file) return choose();
    setBusy(true);
    // In a stable or test slot, only a build of that kind; the other is left for its own slot.
    const hit = await api.findFolders().then((f) => f.runners.find((r) => file.test(r.path) && (test === undefined || r.test === test)), () => undefined);
    if (hit) await add(hit.path);
    else {
      s.toast(t("Palm found no {name} on this PC. Choose its exe yourself.", { name: kind }), true);
      await choose();
    }
    setBusy(false);
  };
  return { kind, busy, choose, setUp };
}

const Name = ({ slot: [name, , , test] }: { slot: Slot }) => (
  <h2>
    {tr(name)}
    {test && <span className="tag test">{t("Test build")}</span>}
    {name === "Vodka" && <span className="tag test">{t("Discontinued")}</span>}
  </h2>
);

/** A runner that is set up: one line, with its folders and the rarer actions behind the arrow. */
function Row({ slot, target, onCopy }: { slot: Slot; target: RunnerTarget; onCopy: (from: string, to: string) => void }) {
  const [name, file, hint, test] = slot;
  const s = useStore();
  const { kind, choose } = useSetUp(slot, target, onCopy);
  const [open, setOpen] = useState(false);
  const [using, setUsing] = useState(false);
  const locked = using || !!s.boot.runner?.running;
  const use = async () => {
    setUsing(true);
    await s.useRunner(target.exe);
    s.toast(t("Palm now installs to {name}", { name: kind }));
    setUsing(false);
  };
  // Another official runner, to copy this one's mods into.
  const other = file && s.boot.targets.find((o) => o.exe !== target.exe && !o.error && KINDS.some(([k, f]) => f && k === base(o.name)));
  const move = (to: boolean) =>
    void s.attempt(async () => s.setBoot(await api.setRunnerTest(target.exe, to)), to ? t("{name} is now your Vodka test build", { name }) : t("{name} is now your stable Vodka", { name }));
  const look = target.error ? "bad" : target.warnings.length || target.running ? "warn" : target.current ? "ok" : "";
  return (
    <li className={open ? "open" : ""}>
      <div className="run-line">
        <span className={`dot ${look}`} />
        <Name slot={slot} />
        <span className="soft num grow">{[target.version && `v${target.version.replace(/^v/, "")}`, tn(target.mods, "1 mod", "{n} mods")].filter(Boolean).join(" · ")}</span>
        {target.running ? (
          <span className="soft">{t("Running")}</span>
        ) : target.current ? (
          <span className="run-used">{t("In use")}</span>
        ) : (
          <Button busy={using} disabled={locked || !!target.error} onClick={() => void use()}>
            {t("Use")}
          </Button>
        )}
        <button type="button" className="icon" aria-expanded={open} aria-label={t("Details of {name}", { name: kind })} title={t("Details")} onClick={() => setOpen(!open)}>
          <ChevronDown size={18} />
        </button>
      </div>
      <Problems t={target} />
      {open && (
        <div className="run-more">
          {!file && <p className="soft">{t(hint)}</p>}
          <Paths
            rows={
              file
                ? [
                    [en("Program"), target.exe],
                    [en("Mods"), target.modsDir],
                    [en("Saves"), target.saves],
                  ]
                : [[en("Mods"), target.exe]]
            }
          />
          <div className="row">
            {other && (
              <Button icon={<Copy size={15} />} disabled={locked} onClick={() => onCopy(target.exe, other.exe)}>
                {t("Copy mods")}
              </Button>
            )}
            <Button kind="quiet" disabled={locked} onClick={() => void choose()}>
              {t("Change")}
            </Button>
            {test !== undefined && (
              <Button kind="quiet" disabled={locked} title={test ? t("Palm took this for a test build. Move it to the stable slot.") : t("Move it to the test build slot.")} onClick={() => move(!test)}>
                {test ? t("It is stable") : t("It is a test build")}
              </Button>
            )}
            {!target.current && (
              <Button kind="quiet" disabled={locked} onClick={() => void s.attempt(async () => s.setBoot(await api.forgetTarget(target.exe)), t("{name} removed from the list. Its files and mods stay.", { name: kind }))}>
                {t("Remove")}
              </Button>
            )}
          </div>
        </div>
      )}
    </li>
  );
}

/** A runner that is not set up: its name and one button. */
function Add({ slot, onCopy }: { slot: Slot; onCopy: (from: string, to: string) => void }) {
  const s = useStore();
  const { kind, busy, setUp } = useSetUp(slot, undefined, onCopy);
  return (
    <li title={t(slot[2])}>
      <div className="run-line">
        <Name slot={slot} />
        <span className="grow" />
        <Button kind="quiet" busy={busy} disabled={busy || !!s.boot.runner?.running} aria-label={t("Set up {name}", { name: kind })} onClick={() => void setUp()}>
          {t("Set up")}
        </Button>
      </div>
    </li>
  );
}

/** Choose the runner Palm installs to, see its folders, and set up more. */
export function Runners() {
  const s = useStore();
  const [tab, setTab] = useState("runners");
  const [copying, setCopying] = useState<{ from: string; to: string } | null>(null);
  const slots = KINDS.map((slot) => ({ slot, target: s.boot.targets.find((x) => base(x.name) === slot[0] && (slot[3] === undefined || x.test === slot[3])) }));
  const missing = slots.filter((x) => !x.target && x.slot[0] !== "Vodka");
  const isCustom = (slot: Slot) => !slot[1] || slot[0] === "Vodka";
  const rows = (custom: boolean) => slots.flatMap(({ slot, target }) => (target && isCustom(slot) === custom ? [<Row key={slot[0] + slot[3]} slot={slot} target={target} onCopy={onCopy} />] : []));
  const onCopy = (from: string, to: string) => setCopying({ from, to });
  return (
    <>
      <Head title={t("Runners")} text={s.boot.runner?.running ? t("{name} is running. Close the game to switch.", { name: s.boot.runner.name }) : t("Palm installs mods to the runner in use. Each keeps its own mods.")} />
      <Tabs
        label={t("Show")}
        value={tab}
        onChange={setTab}
        items={[
          ["runners", t("Runners")],
          ["saves", t("Saves")],
        ]}
      />
      <div className="page-swap runners" key={tab}>
        {tab === "saves" ? (
          <Saves />
        ) : (
          <>
            {rows(false).length > 0 && <ul className="panel run-list">{rows(false)}</ul>}
            {rows(true).length > 0 && (
              <>
                <h3 className="run-head">{t("Custom runners")}</h3>
                <ul className="panel run-list">{rows(true)}</ul>
              </>
            )}
            {missing.length > 0 && (
              <>
                <h3 className="run-head">{t("Add a runner")}</h3>
                <ul className="panel run-list">{missing.map(({ slot }) => <Add key={slot[0] + slot[3]} slot={slot} onCopy={onCopy} />)}</ul>
              </>
            )}
            <VodkaNote />
          </>
        )}
      </div>
      {copying && <Transfer start={copying} onClose={() => setCopying(null)} />}
    </>
  );
}
