// "Report a problem": a short form, then everything that would be sent, then the user's yes.
// It needs nothing of the app around it, so it also opens when the app itself could not start.
import { useEffect, useRef, useState } from "react";
import { ArrowLeft, Check, Copy, ExternalLink, FolderOpen, Save, Send, ShieldCheck } from "lucide-react";
import { api, type Draft, type Made, type Reports, type Sent } from "../api";
import { Button, Modal } from "../ui";
import { setReported, windowLog } from "../problems";
import { en, t, tr } from "../i18n";

const CATEGORIES: [string, string][] = [
  ["crash", en("Palm or the game crashed")],
  ["install", en("Installing a mod failed")],
  ["download", en("Download problem")],
  ["runner", en("Runner problem")],
  ["compatibility", en("Compatibility problem")],
  ["ui", en("Something looks or works wrong")],
  ["performance", en("Palm is slow")],
  ["other", en("Something else")],
];
const OFTEN: [string, string][] = [
  ["once", en("Once")],
  ["sometimes", en("Now and then")],
  ["always", en("Every time")],
];
const FILES: Record<string, string> = {
  "report.json": en("What you wrote, and the versions of Palm, Windows and your runner"),
  "application.log": en("What Palm did last, with errors and warnings"),
  "frontend.log": en("Errors of Palm's window"),
  "crash.log": en("Where Palm itself failed"),
  "game-crash.log": en("The game's last crash report"),
  "vise.log": en("What the script loader VISE wrote"),
  "diagnostics.json": en("Palm's settings, your folders, and failed installs and downloads"),
  "runner-info.json": en("Your runners, their versions and problems"),
  "mod-info.json": en("Your mods, their versions, and warnings"),
};

export function Report({ start, repo, version, onClose }: { start: Partial<Draft>; repo: string; version: string; onClose: () => void }) {
  const [d, setD] = useState<Draft>(() => ({ key: crypto.randomUUID(), title: "", category: "", description: "", steps: "", expected: "", actual: "", frequency: "once", error: "", ...start }));
  const [state, setState] = useState<Reports | null>(null);
  const [made, setMade] = useState<Made | null>(null);
  const [out, setOut] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [sent, setSent] = useState<Sent | null>(null);
  const [saved, setSaved] = useState("");
  const top = useRef<HTMLDivElement>(null);
  useEffect(() => void api.reportState().then(setState, () => {}), []);
  // Each step starts at its top, and a screen reader hears it.
  useEffect(() => {
    if (made || sent) top.current?.focus();
  }, [!!made, !!sent]);

  const set = (p: Partial<Draft>) => setD((all) => ({ ...all, ...p }));
  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    setError("");
    await f().catch((e) => setError(String(e)));
    setBusy(false);
  };
  const chosen = () => ({ ...made!, files: Object.fromEntries(Object.entries(made!.files).filter(([n]) => !out.includes(n))) });
  const text = (k: "steps" | "expected" | "actual", name: string) => (
    <label className="field">
      {name}
      <textarea rows={2} maxLength={2000} value={d[k]} onChange={(e) => set({ [k]: e.target.value })} />
    </label>
  );
  const twin = made?.fingerprint ? state?.sent.find((x) => x.fingerprint === made.fingerprint && x.version === made.version) : undefined;

  if (sent)
    return (
      <Modal title={t("Report a problem")} onClose={onClose} glass foot={<Button kind="main" onClick={onClose}>{t("Done")}</Button>}>
        <div className="report-done" ref={top} tabIndex={-1}>
          <Check size={34} aria-hidden />
          <h3>{t("Thank you. Your report was sent.")}</h3>
          <p>
            {t("Its number is")} <b className="log">{sent.id}</b>
          </p>
          <p className="soft">{t("An answer appears in Inbox, in the side bar.")}</p>
          <Button icon={<Copy size={15} />} onClick={() => void navigator.clipboard.writeText(sent.id)}>
            {t("Copy")}
          </Button>
        </div>
      </Modal>
    );

  if (made)
    return (
      <Modal
        key="review"
        wide
        glass
        title={t("Look through your report")}
        onClose={onClose}
        locked={busy}
        foot={
          <>
            <Button icon={<ArrowLeft size={15} />} disabled={busy} onClick={() => setMade(null)}>
              {t("Back")}
            </Button>
            <Button kind={state?.ready ? "plain" : "main"} icon={<Save size={15} />} disabled={busy} onClick={() => void run(async () => setSaved(await api.reportSave(chosen())))}>
              {t("Save as a file")}
            </Button>
            {state?.ready && (
              <Button
                kind="main"
                icon={<Send size={15} />}
                busy={busy}
                onClick={() =>
                  void run(async () => {
                    const done = await api.reportSend(chosen());
                    setReported(version, start.error ?? "");
                    setSent(done);
                  })
                }
              >
                {t("Send report")}
              </Button>
            )}
          </>
        }
      >
        <div className="report-step" ref={top} tabIndex={-1}>
          <p className="report-safe">
            <ShieldCheck size={20} aria-hidden />
            <span>
              {t("This is everything the report holds. Palm took out the passwords, keys, cookies, email addresses and user names it recognised.")}
              {state?.ready && ` ${t("Nothing is sent until you press Send report.")}`}
            </span>
          </p>
          {state && !state.ready && <p className="soft">{t("This Palm cannot send reports yet. Save the report as a file and add it to a new issue on Palm's GitHub page. Issues are public, so read the report first.")}</p>}
          {twin && <p className="soft">{t("You already reported this error as {id}. Send it again only if you have something to add.", { id: twin.id })}</p>}
          <ul className="report-files">
            {Object.entries(made.files).map(([name, body]) => (
              <li key={name}>
                <input
                  type="checkbox"
                  checked={!out.includes(name)}
                  disabled={busy || name === "report.json"}
                  aria-label={t("Include {name}", { name })}
                  onChange={() => setOut(out.includes(name) ? out.filter((x) => x !== name) : [...out, name])}
                />
                <details>
                  <summary>
                    <b>{name}</b> <small>{t(FILES[name] ?? name)}</small>
                  </summary>
                  <pre className="log snippet" tabIndex={0} aria-label={name}>
                    {body}
                  </pre>
                </details>
              </li>
            ))}
          </ul>
          {error && <p className="bad-text" role="alert">{tr(error)}</p>}
          {saved && (
            <div className="row" role="status">
              <span className="soft">{t("The report is saved.")}</span>
              <Button icon={<FolderOpen size={15} />} onClick={() => void run(() => api.reveal(saved))}>
                {t("Show file")}
              </Button>
              {!state?.ready && repo && (
                <Button icon={<ExternalLink size={15} />} onClick={() => void run(() => api.openUrl(`${repo}/issues`))}>
                  {t("Palm's GitHub issues")}
                </Button>
              )}
            </div>
          )}
        </div>
      </Modal>
    );

  return (
    <Modal
      key="write"
      glass
      title={t("Report a problem")}
      onClose={onClose}
      foot={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="main" busy={busy} disabled={!d.title.trim() || !d.category} onClick={() => void run(async () => setMade(await api.reportMake(d, windowLog())))}>
            {t("Look through it")}
          </Button>
        </>
      }
    >
      <p className="soft">{t("Tell what went wrong. Palm adds its log and your setup, and shows you all of it before anything is sent.")}</p>
      <label className="field">
        {t("What is the problem?")}
        <input data-focus maxLength={140} value={d.title} placeholder={t("In one sentence")} onChange={(e) => set({ title: e.target.value })} />
      </label>
      <div className="report-two">
        <label className="field">
          {t("What is it about?")}
          <select value={d.category} onChange={(e) => set({ category: e.target.value })}>
            <option value="" disabled>
              {t("Choose")}
            </option>
            {CATEGORIES.map(([id, name]) => (
              <option key={id} value={id}>
                {t(name)}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          {t("How often does it happen?")}
          <select value={d.frequency} onChange={(e) => set({ frequency: e.target.value })}>
            {OFTEN.map(([id, name]) => (
              <option key={id} value={id}>
                {t(name)}
              </option>
            ))}
          </select>
        </label>
      </div>
      <label className="field">
        {t("What happened? (optional)")}
        <textarea rows={4} maxLength={4000} value={d.description} onChange={(e) => set({ description: e.target.value })} />
      </label>
      {d.error && (
        <p className="report-error">
          <small>{t("The error")}</small>
          <span className="log">{tr(d.error)}</span>
        </p>
      )}
      <details className="report-more">
        <summary>{t("Add more details (optional)")}</summary>
        {text("steps", t("How can it be repeated, step by step?"))}
        {text("expected", t("What should have happened?"))}
        {text("actual", t("What happened instead?"))}
      </details>
      {error && <p className="bad-text" role="alert">{tr(error)}</p>}
    </Modal>
  );
}

/** Reports of this PC, in Settings. */
export function MyReports({ onError }: { onError: (e: string) => void }) {
  const [all, setAll] = useState<Reports | null>(null);
  const [busy, setBusy] = useState(false);
  const load = () => api.reportState().then(setAll, () => {});
  useEffect(() => void load(), []);
  if (!all || (!all.sent.length && !all.waiting.length)) return null;
  const act = async (f: () => Promise<unknown>) => {
    setBusy(true);
    await f().catch((e) => onError(String(e)));
    await load();
    setBusy(false);
  };
  return (
    <ul className="report-mine" aria-label={t("Your reports")}>
      {all.waiting.map((r) => (
        <li key={r.key}>
          <span>{r.title}</span>
          <small>{t("Waiting to be sent")}</small>
          <Button busy={busy} onClick={() => void act(async () => (await api.reportRetry()) && onError(t("The report could not be sent yet.")))}>
            {t("Send now")}
          </Button>
          <Button kind="quiet" disabled={busy} aria-label={`${t("Delete")}: ${r.title}`} onClick={() => void act(() => api.reportDrop(r.key))}>
            {t("Delete")}
          </Button>
        </li>
      ))}
      {all.sent.slice(0, 5).map((r) => (
        <li key={r.key}>
          <span>{r.title}</span>
          <small className="log">{r.id}</small>
        </li>
      ))}
    </ul>
  );
}
