// Make a modpack, or a new version of one: what it is, which runner, which mods, then a last look before everyone sees it.
import { useEffect, useMemo, useState } from "react";
import { ArrowLeft, ArrowRight, Check, Cpu, Globe, Layers, Loader2, Plus, Replace, Search, Send, ShieldCheck, Trash2, TriangleAlert, Wrench } from "lucide-react";
import { api, type ModInfo, type PackDraft, type PackMod, type Scan } from "../api";
import { INTENSITY, PACK_RUNNERS, toDecide } from "../packs";
import { Art, Button, Empty, Modal, useStore } from "../ui";
import { en, t, tn, tr } from "../i18n";
import { finds, wordsOf } from "../search";

/** Unfinished packs stay here until published, so nothing is lost by looking at another page. */
export const DRAFT = "palm.modpacks.draft.";
const STEPS = [en("Details"), en("Runner"), en("Mods"), en("Review")];
const MOST = 100;
type Work = PackDraft & { creator: string; note: string; base: number | null };
const BLANK: Work = { name: "", about: "", runner: { kind: "", name: "", link: "" }, intensity: "", mods: [], creator: "", note: "", base: null };

const read = (key: string): Work | null => {
  try {
    return { ...BLANK, ...(JSON.parse(localStorage.getItem(key) ?? "null") as Work) };
  } catch {
    return null;
  }
};
const secure = (link: string) => {
  try {
    const u = new URL(link.trim());
    return u.protocol === "https:" && u.hostname.includes(".") && !u.username;
  } catch {
    return false;
  }
};

export function PackEditor({ id, onBack, onDone }: { /** Null: a new one. */ id: string | null; onBack: () => void; onDone: (id: string) => void }) {
  const s = useStore();
  const key = DRAFT + (id ?? "new");
  const [w, setW] = useState<Work | null>(() => (localStorage.getItem(key) ? read(key) : id ? null : BLANK));
  const [error, setError] = useState("");
  const [step, setStep] = useState(0);
  const [tried, setTried] = useState(false);
  const [known, setKnown] = useState<string | null>(null);
  const [adding, setAdding] = useState<{ instead?: string } | null>(null);
  const [scans, setScans] = useState<Record<string, Scan>>({});
  const [busy, setBusy] = useState(false);

  const fetchIt = () =>
    void api.packOpen(id!).then(
      ({ pack }) => (setError(""), setW({ ...BLANK, name: pack.name, about: pack.about, runner: pack.runner, intensity: pack.intensity, mods: pack.mods, base: pack.version })),
      (e) => setError(String(e)),
    );
  useEffect(() => {
    if (id && !w) fetchIt();
    // Only a first pack asks for a creator name.
    void api.packsMine().then((m) => setKnown(m.name), () => setKnown(""));
  }, []);
  const set = (x: Partial<Work>) =>
    setW((o) => {
      const next = { ...o!, ...x };
      localStorage.setItem(key, JSON.stringify(next));
      return next;
    });

  // What each mod's download holds, for the last step.
  const wanted = step === 3 ? JSON.stringify(w?.mods.map((m) => [m.uid, m.version])) : "";
  useEffect(() => {
    if (!wanted) return;
    let off = false;
    setScans({});
    for (const [uid, version] of JSON.parse(wanted) as [string, string | null][]) void api.packScan(uid, version).then((x) => off || setScans((all) => ({ ...all, [uid]: x })));
    return () => void (off = true);
  }, [wanted]);

  const back = (
    <Button kind="quiet" icon={<ArrowLeft size={16} />} onClick={onBack}>
      {t("Your modpacks")}
    </Button>
  );
  if (!w)
    return (
      <>
        {back}
        {error ? (
          <Empty title={t("Modpacks could not be loaded")} text={tr(error)}>
            <Button onClick={fetchIt}>{t("Try again")}</Button>
          </Empty>
        ) : (
          <div className="card ghost" role="status" aria-label={t("Loading")} />
        )}
      </>
    );

  const first = !id && known === "";
  const programs = w.mods.filter((m) => toDecide(scans[m.uid]).length);
  const gone = w.mods.filter((m) => scans[m.uid]?.state === "gone");
  const checking = w.mods.some((m) => !scans[m.uid]);
  const why = (m: PackMod, file: string) => m.programs.find((p) => p.file === file)?.why ?? "";
  // What is missing on each step, in words.
  const lacks: string[][] = [
    [
      w.name.trim().length < 3 && t("The name needs at least 3 characters"),
      w.about.trim().length < 10 && t("The description needs at least 10 characters"),
      first && !/^[A-Za-z0-9][A-Za-z0-9_.-]{1,22}[A-Za-z0-9]$/.test(w.creator.trim()) && t("A creator name has 3 to 24 letters, digits, dots, dashes or underscores"),
    ],
    [
      (!w.runner.kind || (w.runner.kind === "specific" && !w.runner.name)) && t("Choose the runner this modpack is for"),
      w.runner.kind === "custom" && !secure(w.runner.link) && t("A custom runner needs a link that starts with https://"),
      !w.intensity && t("Choose how demanding this modpack is"),
    ],
    [!w.mods.length && t("Add at least one mod")],
    [
      checking && t("Palm is still checking the mods"),
      gone.length > 0 && t("Others cannot get these versions: {list}. Choose another version or remove them.", { list: gone.map((m) => m.name).join(", ") }),
      ...programs.filter((m) => toDecide(scans[m.uid]).some((p) => !why(m, p.file).trim())).map((m) => t("Say why {name} comes with a program", { name: m.name })),
    ],
  ].map((l) => l.filter((x): x is string => !!x));
  const missing = lacks[step]!;

  const publish = async () => {
    setBusy(true);
    let done = "";
    await s.attempt(async () => {
      const mods = w.mods.map((m) => {
        const scan = scans[m.uid];
        // The tag its source uses, so that everyone gets exactly this file.
        return { ...m, version: m.version && (scan?.version ?? m.version), programs: toDecide(scan).map((p) => ({ file: p.file, why: why(m, p.file).trim() })) };
      });
      const { creator, note, base, ...pack } = w;
      done = (await api.packPublish({ ...pack, mods }, creator.trim(), id, base, note)).id;
    }, id ? t("The new version is out") : t("{name} is published", { name: w.name.trim() }));
    setBusy(false);
    if (!done) return;
    localStorage.removeItem(key);
    onDone(done);
  };
  const next = () => {
    if (missing.length) return setTried(true);
    setTried(false);
    if (step < 3) setStep(step + 1);
    else void publish();
  };

  return (
    <>
      <div className="bar">
        {back}
        {localStorage.getItem(key) && (
          <Button
            kind="quiet"
            icon={<Trash2 size={14} />}
            onClick={() => {
              localStorage.removeItem(key);
              onBack();
            }}
          >
            {id ? t("Discard changes") : t("Discard draft")}
          </Button>
        )}
      </div>
      <h1>{id ? t("New version of {name}", { name: w.name }) : t("Create a modpack")}</h1>
      <ol className="pack-steps">
        {STEPS.map((name, i) => (
          <li key={name}>
            <button type="button" aria-current={i === step ? "step" : undefined} disabled={i > step && lacks.slice(0, i).some((l) => l.length)} onClick={() => (setTried(false), setStep(i))}>
              <i>{i < step ? <Check size={13} strokeWidth={3} /> : i + 1}</i>
              {t(name)}
            </button>
          </li>
        ))}
      </ol>

      <section className="panel pack-form">
        {step === 0 && (
          <>
            <label className="field">
              {t("Name")}
              <input maxLength={60} value={w.name} onChange={(e) => set({ name: e.target.value })} placeholder={t("Leonida at night")} />
            </label>
            <label className="field">
              {t("Description")}
              <textarea rows={5} maxLength={1500} value={w.about} onChange={(e) => set({ about: e.target.value })} placeholder={t("What does it change, and who is it for?")} />
            </label>
            {first && (
              <label className="field">
                {t("Your creator name")}
                <input maxLength={24} value={w.creator} onChange={(e) => set({ creator: e.target.value })} />
                <small>{t("Everyone sees it on your modpacks. It cannot be changed later, so do not use your real name.")}</small>
              </label>
            )}
          </>
        )}
        {step === 1 && (
          <>
            <h2>{t("Which runner is it for?")}</h2>
            <div className="seg pack-kinds" role="group" aria-label={t("Which runner is it for?")}>
              {(
                [
                  ["specific", Cpu, t("One runner"), t("Made and tested for one runner Palm supports.")],
                  ["custom", Wrench, t("Custom runner"), t("For another runner. You must link it.")],
                  ["universal", Globe, t("Universal"), t("Works with every runner Palm supports.")],
                ] as const
              ).map(([kind, Icon, name, about]) => (
                <button key={kind} type="button" aria-pressed={w.runner.kind === kind} onClick={() => w.runner.kind !== kind && set({ runner: { kind, name: "", link: "" } })}>
                  <Icon size={20} aria-hidden />
                  <span>
                    <b>{name}</b>
                    <small>{about}</small>
                  </span>
                </button>
              ))}
            </div>
            {w.runner.kind === "specific" && (
              <div className="chips" role="group" aria-label={t("Runner")}>
                {PACK_RUNNERS.map((name) => (
                  <button key={name} type="button" aria-pressed={w.runner.name === name} onClick={() => set({ runner: { kind: "specific", name, link: "" } })}>
                    {name}
                  </button>
                ))}
              </div>
            )}
            {w.runner.kind === "custom" && (
              <>
                <label className="field">
                  {t("Link to the runner (required)")}
                  <input type="url" required maxLength={300} value={w.runner.link} onChange={(e) => set({ runner: { ...w.runner, link: e.target.value } })} placeholder="https://github.com/author/runner" />
                  <small>{t("Everyone who opens your modpack sees this link. Without it you cannot publish.")}</small>
                </label>
                <label className="field">
                  {t("Name of the runner")}
                  <input maxLength={60} value={w.runner.name} onChange={(e) => set({ runner: { ...w.runner, name: e.target.value } })} />
                </label>
              </>
            )}
            {w.runner.kind === "universal" && <p className="soft">{t("Choose this only if every mod in it works on every supported runner. Palm shows your word to everyone.")}</p>}
            <h2>{t("How demanding is it?")}</h2>
            <div className="seg pack-kinds" role="group" aria-label={t("Usage intensity")}>
              {Object.entries(INTENSITY).map(([k, x]) => (
                <button key={k} type="button" aria-pressed={w.intensity === k} onClick={() => set({ intensity: k })}>
                  <span className={`pack-load ${k}`} aria-hidden>
                    <span>
                      {[1, 2, 3, 4].map((n) => (
                        <i key={n} className={n <= x.bars ? "on" : ""} />
                      ))}
                    </span>
                  </span>
                  <span>
                    <b>{t(x.name)}</b>
                    <small>{t(x.about)}</small>
                  </span>
                </button>
              ))}
            </div>
          </>
        )}
        {step === 2 && (
          <>
            <div className="bar">
              <h2>
                {t("Mods")} <small>{w.mods.length}</small>
              </h2>
              <div className="row">
                <Button
                  icon={<Layers size={15} />}
                  disabled={w.mods.length >= MOST}
                  onClick={() => {
                    const more = s.installed.map((i) => i.record).filter((r) => r.info.source !== "file" && !w.mods.some((m) => m.uid === r.info.uid));
                    set({ mods: [...w.mods, ...more.map((r) => ({ uid: r.info.uid, name: r.info.name, version: r.version, programs: [] }))].slice(0, MOST) });
                    if (!more.length) s.toast(t("Nothing to add. Mods from a file on your PC cannot be shared."));
                  }}
                >
                  {t("Add all my installed mods")}
                </Button>
                <Button kind="main" icon={<Plus size={15} />} disabled={w.mods.length >= MOST} onClick={() => setAdding({})}>
                  {t("Add mods")}
                </Button>
              </div>
            </div>
            {!w.mods.length && <Empty title={t("No mods yet")} text={t("Add mods from Discover, or the ones you have installed.")} />}
            {w.mods.length > 1 && <p className="soft">{t("Palm installs them from top to bottom, VISE and ViceHook first. Put a mod above the ones that need it. If two bring the same file, the upper one is installed and Palm refuses the lower one.")}</p>}
            <ol className="pack-mods">
              {w.mods.map((m, i) => {
                const listed = s.catalogue?.mods.find((x) => x.uid === m.uid);
                const mine = s.installed.find((i) => i.record.info.uid === m.uid)?.record.version;
                const versions = [...new Set([m.version, mine, listed?.version].filter((v): v is string => !!v))];
                return (
                  <li key={m.uid}>
                    <select className="pack-at num" value={i} disabled={w.mods.length < 2} aria-label={t("Place of {name} in the install order", { name: m.name })} title={t("Place of {name} in the install order", { name: m.name })} onChange={(e) => set({ mods: w.mods.filter((x) => x !== m).toSpliced(Number(e.target.value), 0, m) })}>
                      {w.mods.map((x, n) => (
                        <option key={x.uid} value={n}>
                          {n + 1}
                        </option>
                      ))}
                    </select>
                    {listed && <Art mod={listed} size="row" />}
                    <div>
                      <b>{listed?.name ?? m.name}</b>
                      <small>{listed ? t("by {author}", { author: listed.author || t("unknown") }) : m.uid}</small>
                    </div>
                    <select value={m.version ?? ""} aria-label={t("Version of {name}", { name: m.name })} onChange={(e) => set({ mods: w.mods.map((x) => (x === m ? { ...x, version: e.target.value || null } : x)) })}>
                      {versions.map((v) => (
                        <option key={v} value={v}>
                          {v}
                        </option>
                      ))}
                      <option value="">{t("Always the newest")}</option>
                    </select>
                    <button type="button" className="icon" aria-label={t("Replace {name}", { name: m.name })} title={t("Replace {name}", { name: m.name })} onClick={() => setAdding({ instead: m.uid })}>
                      <Replace size={16} />
                    </button>
                    <button type="button" className="icon" aria-label={t("Remove {name}", { name: m.name })} title={t("Remove {name}", { name: m.name })} onClick={() => set({ mods: w.mods.filter((x) => x !== m) })}>
                      <Trash2 size={16} />
                    </button>
                  </li>
                );
              })}
            </ol>
          </>
        )}
        {step === 3 && (
          <>
            <dl className="facts">
              {(
                [
                  [t("Name"), w.name],
                  [t("Description"), w.about],
                  [t("Runner"), w.runner.kind === "universal" ? t("Universal") : w.runner.kind === "custom" ? `${t("Custom runner")}: ${[w.runner.name, w.runner.link].filter(Boolean).join(", ")}` : w.runner.name],
                  [t("Usage intensity"), t(INTENSITY[w.intensity]?.name ?? "")],
                ] as const
              ).map(([k, v]) => (
                <div key={k}>
                  <dt>{k}</dt>
                  <dd className="pack-text">{v}</dd>
                </div>
              ))}
            </dl>
            <h2>
              {t("Mods")} <small>{w.mods.length}</small>
            </h2>
            <ul className="pack-mods">
              {w.mods.map((m) => {
                const x = scans[m.uid];
                return (
                  <li key={m.uid} className={toDecide(x).length ? "tall" : ""}>
                    {!x ? <Loader2 size={16} className="spin" aria-label={t("Checking")} /> : x.state === "clean" || x.state === "programs" && !toDecide(x).length ? <ShieldCheck size={16} className="ok-text" aria-hidden /> : <TriangleAlert size={16} className="warn-text" aria-hidden />}
                    <div>
                      <b>{m.name}</b>
                      <small>
                        {m.version ? (x?.version ?? m.version) : t("Always the newest")}
                        {x && ` · ${x.state === "clean" ? t("No program found") : x.state === "programs" ? t("Comes with a program: {list}", { list: x.programs.map((p) => p.file).join(", ") }) : x.state === "gone" ? t("This version is no longer offered") : x.state === "failed" ? tr(x.why) : t("Can only be checked once downloaded")}`}
                      </small>
                      {toDecide(x).map(({ file }) => (
                        <label key={file} className="field">
                          {t("What is {file} for, and does the mod need it?", { file: file.split("/").pop()! })}
                          <input maxLength={300} value={why(m, file)} onChange={(e) => set({ mods: w.mods.map((y) => (y === m ? { ...y, programs: [...y.programs.filter((p) => p.file !== file), { file, why: e.target.value }] } : y)) })} />
                          <small>{t("Shown as your word to everyone before they install.")}</small>
                        </label>
                      ))}
                    </div>
                  </li>
                );
              })}
            </ul>
            {id && (
              <label className="field">
                {t("What is new in this version?")}
                <textarea rows={3} maxLength={500} value={w.note} onChange={(e) => set({ note: e.target.value })} />
              </label>
            )}
            <p className="soft">{id ? t("Everyone who opens or installs this modpack gets this version from now on.") : t("Everyone with Palm can see and install it. No mod files are uploaded: each mod still comes from its author.")}</p>
          </>
        )}
        {(tried || step === 3) &&
          missing.map((x) => (
            <p key={x} className="warn-text" role="alert">
              {x}
            </p>
          ))}
        <div className="row end">
          {step > 0 && (
            <Button icon={<ArrowLeft size={15} />} onClick={() => (setTried(false), setStep(step - 1))}>
              {t("Back")}
            </Button>
          )}
          <Button kind="main" busy={busy} disabled={step === 3 && missing.length > 0} icon={step === 3 ? <Send size={15} /> : <ArrowRight size={15} />} onClick={next}>
            {step < 3 ? t("Next") : id ? t("Publish the new version") : t("Publish")}
          </Button>
        </div>
      </section>
      {adding && (
        <Picker
          taken={w.mods}
          instead={w.mods.find((m) => m.uid === adding.instead)}
          onPick={(m) => {
            const mine = s.installed.find((i) => i.record.info.uid === m.uid)?.record.version;
            const one = { uid: m.uid, name: m.name, version: mine ?? m.version, programs: [] };
            set({ mods: adding.instead ? w.mods.map((x) => (x.uid === adding.instead ? one : x)) : [...w.mods, one] });
            if (adding.instead) setAdding(null);
          }}
          onClose={() => setAdding(null)}
        />
      )}
    </>
  );
}

/** Mods others can get too: those in Discover, and installed ones that came from there. */
function Picker({ taken, instead, onPick, onClose }: { taken: PackMod[]; instead?: PackMod; onPick: (m: ModInfo) => void; onClose: () => void }) {
  const s = useStore();
  const [q, setQ] = useState("");
  const all = useMemo(() => {
    const mine = s.installed.map((i) => i.record.info).filter((m) => m.source !== "file");
    return [...new Map([...mine, ...(s.catalogue?.mods ?? [])].map((m) => [m.uid, m])).values()];
  }, [s.installed, s.catalogue]);
  const words = wordsOf(q);
  const hits = all.filter((m) => finds(`${m.name} ${m.author}`, words));
  return (
    <Modal wide title={instead ? t("Replace {name}", { name: instead.name }) : t("Add mods")} onClose={onClose} foot={<Button onClick={onClose}>{t("Done")}</Button>}>
      <label className="search">
        <Search size={19} aria-hidden />
        <input data-focus value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Search {n} GTA VI mods", { n: all.length })} aria-label={t("Search mods")} />
      </label>
      <ul className="pack-mods pack-pickable">
        {hits.slice(0, 60).map((m) => {
          const has = taken.some((x) => x.uid === m.uid);
          return (
            <li key={m.uid}>
              <Art mod={m} size="row" />
              <div>
                <b>{m.name}</b>
                <small>{t("by {author}", { author: m.author || t("unknown") })}</small>
              </div>
              <Button icon={has ? <Check size={14} /> : <Plus size={14} />} disabled={has || taken.length >= MOST + (instead ? 1 : 0)} aria-label={t("Add {name}", { name: m.name })} onClick={() => onPick(m)}>
                {has ? t("Added") : instead ? t("Choose") : t("Add")}
              </Button>
            </li>
          );
        })}
      </ul>
      <p className="soft">{hits.length > 60 ? t("Only the first 60 are shown. Type more of the name.") : tn(hits.length, "1 mod", "{n} mods")}</p>
    </Modal>
  );
}
