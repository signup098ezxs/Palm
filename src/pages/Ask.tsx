import { useEffect, useRef, useState } from "react";
import { Ban, Download, ExternalLink, Loader2, RefreshCw, ShieldAlert, ShieldCheck, TriangleAlert } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { api, pickMod, size, VICEHOOK, type Blocked, type NewFile, type Place, type Review, type SiteNews, type Word } from "../api";
import type { Ask } from "../install";
import { Button, Findings, Modal, Run, useStore } from "../ui";
import { t, tn, tr } from "../i18n";

const OVERLAP = ["Another mod uses the same files", "Would replace part of the runner"];
const CHOOSE = "Choose a version";
const GAME = "Replaces game files";
const MENU = "You already have a mod menu";
const onlyMenus = (r: Review) => {
  const list = r.report.findings.filter((f) => f.level === "block" || f.level === "warn");
  return list.length > 0 && list.every((f) => f.title === MENU);
};

export function AskDialog({ ask }: { ask: Ask }) {
  if (ask.blocked) return <Stopped key={ask.uid} ask={ask} b={ask.blocked} />;
  if (ask.program) return <Program key={ask.uid} ask={ask} file={!!ask.program.path} />;
  if (ask.word) return <Doubt ask={ask} word={ask.word} />;
  return ask.review ? <Problem ask={ask} first={ask.review} /> : <ByHand key={ask.uid} ask={ask} />;
}

/** The mod holds a program and programs are blocked. The user may let this one through. */
function Program({ ask, file }: { ask: Ask; file: boolean }) {
  const s = useStore();
  const mod = s.catalogue?.mods.find((m) => m.uid === ask.uid);
  const page = mod?.repoUrl || mod?.page;
  return (
    <Modal
      wide
      title={t("{name} comes with a program", { name: ask.name })}
      onClose={() => ask.answer(null)}
      foot={
        <>
          {page && (
            <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(page))}>
              {t("Open its page")}
            </Button>
          )}
          <Button kind="danger" onClick={() => ask.answer("go")}>
            {file ? t("Allow just this file") : t("Allow just this mod")}
          </Button>
          <Button kind="main" data-focus onClick={() => ask.answer(null)}>
            {t("Keep it blocked")}
          </Button>
        </>
      }
    >
      <div className="unsafe">
        <p>{t("Palm blocks programs (.exe) in mods. You can make an exception here.")}</p>
        <ul>
          <li>
            <ShieldCheck size={20} aria-hidden />
            <b>{t("The block stays on")}</b>
            <span>{file ? t("Only this one file gets through. Palm asks again for any other.") : t("Only this mod gets through. Every other mod with a program stays blocked.")}</span>
          </li>
          <li>
            <RefreshCw size={20} aria-hidden />
            <b>{t("Its program is installed too")}</b>
            <span>{file ? t("Palm never starts it, but the mod may.") : t("Its later updates bring theirs without asking. Palm never starts one, but the mod may. You can take this back in Settings, Behaviour.")}</span>
          </li>
          <li>
            <ShieldAlert size={20} aria-hidden />
            <b>{t("Only if you trust the author")}</b>
            <span>{t("A program can steal passwords, delete your files or install a virus. Palm cannot tell whether it is safe.")}</span>
          </li>
        </ul>
      </div>
    </Modal>
  );
}

/** Nobody has confirmed the mod on the runner in use, or somebody confirmed that it fails there. */
function Doubt({ ask, word }: { ask: Ask; word: Word }) {
  const s = useStore();
  const { runner } = word;
  const no = word.status === "no";
  const others = s.catalogue?.mods.find((m) => m.uid === ask.uid)?.runners.filter((w) => w.runner !== runner && w.status === "yes") ?? [];
  return (
    <Modal
      title={no ? t("Not supported on {runner}", { runner }) : t("Runner compatibility unknown")}
      onClose={() => ask.answer(null)}
      foot={
        <>
          <Button onClick={() => ask.answer(null)}>{t("Cancel")}</Button>
          <Button kind={no ? "danger" : "main"} onClick={() => ask.answer("go")}>
            {t("Continue Anyway")}
          </Button>
        </>
      }
    >
      <p>
        {no
          ? t("{name} is reported not to work with {runner}. It may do nothing, or crash the game at start.", { name: ask.name, runner })
          : t("Palm could not verify whether {name} works with {runner}. It may still work, but compatibility has not been confirmed.", { name: ask.name, runner })}
      </p>
      {word.kind !== "none" && <p className="soft">{tr(word.text)}.</p>}
      {word.quote && <p className="quote">“{word.quote}”</p>}
      {others.length > 0 && (
        <p className="row soft">
          {t("Confirmed on:")} {others.map((w) => <Run key={w.runner} word={w} />)}
        </p>
      )}
    </Modal>
  );
}

/** Windows Security blocked the download. The user looks into it, then allows it in Windows or here, or leaves it out. */
function Stopped({ ask, b }: { ask: Ask; b: Blocked }) {
  const s = useStore();
  const [opened, setOpened] = useState(false);
  const [sure, setSure] = useState(false);
  const [busy, setBusy] = useState(false);
  const answer = useRef(ask.answer);
  // Back from Windows Security: try again, once.
  useEffect(() => {
    if (!opened) return;
    const back = () => answer.current("go");
    window.addEventListener("focus", back, { once: true });
    return () => window.removeEventListener("focus", back);
  }, [opened]);
  const inner = b.inner.length === 1 ? b.inner[0]!.split(/[\\/]/).pop() : undefined;
  const all = b.inner.length > 1 && (
    <ul className="flagged">
      {b.inner.map((f) => <li key={f}>{f}</li>)}
    </ul>
  );
  if (sure) {
    const allow = async () => {
      setBusy(true);
      const ok = await s.attempt(() => api.allowBlocked(ask.uid!));
      setBusy(false);
      if (ok) ask.answer("go");
    };
    return (
      <Modal
        title={all ? t("Allow {n} files through Windows Security?", { n: b.inner.length }) : t("Allow {file} through Windows Security?", { file: inner ?? b.file })}
        onClose={() => !busy && ask.answer(null)}
        foot={
          <>
            <Button disabled={busy} onClick={() => setSure(false)}>{t("Back")}</Button>
            <Button kind="danger" busy={busy} disabled={busy} onClick={() => void allow()}>{t("Allow and install")}</Button>
          </>
        }
      >
        {b.threat && <p><b>{all ? t("Windows Security detected these files as {threat}.", { threat: b.threat }) : t("Windows Security detected this file as {threat}.", { threat: b.threat })}</b></p>}
        {all}
        <p>{t("If it really is malware, it can steal your passwords, delete your files or take over your PC. Palm cannot tell whether it is safe.")}</p>
        <p>{all ? t("Palm adds all of them to the exclusions of Windows Security, for the runner in use and Palm's own folders. Files with these names are no longer checked there, later versions of the mod included.") : t("Palm adds the file to the exclusions of Windows Security, for the runner in use and Palm's own folders. Files with this name are no longer checked there, later versions of the mod included.")}</p>
        <p>{t("The exclusion stays after you uninstall the mod. You can remove it in Windows Security: Virus & threat protection, Manage settings, Exclusions.")}</p>
        <p className="soft">{t("Windows asks for your permission next. Then Palm tries the install again. If Windows finds more in the unpacked files, Palm stops and asks once more.")}</p>
      </Modal>
    );
  }
  return (
    <Modal
      title={t("Windows Security blocked {name}", { name: ask.name })}
      onClose={() => ask.answer(null)}
      foot={
        <>
          <Button onClick={() => ask.answer(null)}>{t("Cancel")}</Button>
          <Button onClick={() => ask.answer("go")}>{t("Try again")}</Button>
          {ask.uid && (b.threat || b.sha256) && (
            <Button kind="danger" onClick={() => (setOpened(false), setSure(true))}>{t("Allow through security?")}</Button>
          )}
          <Button kind="main" onClick={() => void s.attempt(() => api.openProtectionHistory()).then((ok) => ok && setOpened(true))}>
            {t("Open Protection history")}
          </Button>
        </>
      }
    >
      <p>{t("Nothing was installed. It can be a false alarm, but Palm cannot tell.")}</p>
      <dl className="facts">
        <dt>{t("File")}</dt>
        <dd>
          {inner ? t("{inner} in {file}", { inner, file: b.file }) : b.file}
          {all}
        </dd>
        {b.threat && (
          <>
            <dt>{t("Detected as")}</dt>
            <dd>
              {b.threat}
              {b.threat.split(", ").every((x) => x.endsWith("!ml")) && <small>{t("A guess by machine learning, not a match with known malware.")}</small>}
            </dd>
          </>
        )}
        {b.from && (
          <>
            <dt>{t("Source")}</dt>
            <dd>
              {b.from}
              {b.published && <small>{t("Same file as published there. That does not make it safe.")}</small>}
            </dd>
          </>
        )}
      </dl>
      <h3>{t("Check it before you decide")}</h3>
      <ol className="stopped">
        {b.sha256 && (
          <li>
            <p>{t("See what about 70 other antivirus programs say. Palm sends only the file's checksum. Many hits: leave the mod out. A new file may have no results yet.")}</p>
            <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(`https://www.virustotal.com/gui/file/${b.sha256}`))}>
              {t("Check on VirusTotal")}
            </Button>
          </li>
        )}
        <li>
          <p>{t("Only if you trust the author: open Protection history, find this file, and choose Actions, Allow on device. It then runs in your game with full access to your PC. Windows may also let through other files it detects under the same name.")}</p>
        </li>
        <li>
          <p>{t("Come back to Palm. It downloads the file again, makes sure it is the same one, and has it checked again.")}</p>
        </li>
      </ol>
    </Modal>
  );
}

/** The author shares the mod in a way Palm must not automate, so the user takes over. */
function ByHand({ ask }: { ask: Ask }) {
  const s = useStore();
  const mod = s.catalogue?.mods.find((m) => m.uid === ask.uid);
  const close = () => ask.answer(null);
  const [opened, setOpened] = useState(false);
  // Fixed when the question comes up, so a catalogue refresh cannot switch windows halfway.
  const [own] = useState(!!ask.site && s.boot.settings.pagesInBrowser && !!mod?.page);
  // What the window on the mod's page is doing. It opens by itself, so one press on the site's Download is all that is left.
  const [page, setPage] = useState<SiteNews["state"] | "open" | "broken" | null>(ask.site && !own ? "open" : null);
  const [tries, setTries] = useState(0);
  const [maybe, setMaybe] = useState<NewFile[]>([]);
  const answer = useRef(ask.answer);
  // Once its page is open, look for the download until it arrives.
  useEffect(() => {
    if (!opened || !ask.uid) return;
    const since = Date.now() - 1000;
    let before = new Map<string, number>();
    let stop = false;
    const look = async () => {
      const files = await api.browserFiles(ask.uid!, since).catch(() => []);
      if (stop) return;
      // The same size twice means the browser is done writing.
      const ready = files.filter((f) => before.get(f.path) === f.size);
      before = new Map(files.map((f) => [f.path, f.size]));
      const sure = ready.filter((f) => f.sure);
      if (sure.length === 1) return answer.current({ path: sure[0].path });
      setMaybe(ready);
      timer = setTimeout(look, 1200);
    };
    let timer = setTimeout(look, 600);
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [opened, ask.uid]);
  const sent = useRef(false);
  useEffect(() => {
    if (!own || sent.current) return;
    sent.current = true;
    void s.attempt(() => api.openUrl(mod!.page)).then((ok) => ok && setOpened(true));
  }, [own, mod, s]);
  useEffect(() => {
    if (!ask.site || !ask.uid || own) return;
    let stop = false;
    setPage("open");
    const off = listen<SiteNews>("site", ({ payload: n }) => {
      if (stop || n.uid !== ask.uid) return;
      if (n.state === "done" && n.path) answer.current({ path: n.path });
      else if (n.state === "program") answer.current("program");
      else setPage((was) => (n.state === "closed" && was === "broken" ? was : n.state));
    });
    void off.then(() => !stop && api.siteOpen(ask.uid!).catch(() => !stop && setPage("broken")));
    return () => {
      stop = true;
      void off.then((f) => f());
      void api.siteClose();
    };
  }, [ask.site, ask.uid, own, tries]);
  if (page && page !== "broken" && !opened)
    return (
      <Modal
        title={t("Press Download on the page")}
        onClose={close}
        foot={
          <>
            <Button onClick={close}>{t("Cancel")}</Button>
            {mod?.page && page !== "started" && (
              <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(mod.page)).then(() => (setOpened(true), api.siteClose()))}>
                {t("Use my browser")}
              </Button>
            )}
            {page === "closed" && (
              <Button kind="main" onClick={() => setTries(tries + 1)}>
                {t("Open the page again")}
              </Button>
            )}
          </>
        }
      >
        {page === "started" ? (
          <p className="waiting" role="status">
            <Loader2 size={17} className="spin" /> {t("Downloading {name}. Palm installs it when it is done.", { name: ask.name })}
          </p>
        ) : (
          <>
            <p>{t("{name} is on a site that lets people download, but not programs. Press Download in the window Palm opened. Palm does the rest.", { name: ask.name })}</p>
            {page === "failed" && <p className="bad-text">{t("The download did not finish. Press Download again.")}</p>}
            {page === "refused" && <p className="bad-text">{t("That was not a mod file Palm can install, so Palm did not save it.")}</p>}
          </>
        )}
      </Modal>
    );
  return (
    <Modal
      title={t("This one needs you")}
      onClose={close}
      foot={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          {mod?.page && (
            <Button kind={opened ? undefined : "main"} icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(mod.page)).then(() => setOpened(true))}>
              {t("Open its page")}
            </Button>
          )}
          <Button onClick={() => void pickMod().then((path) => path && ask.answer({ path }))}>
            {t("Choose the file")}
          </Button>
        </>
      }
    >
      <p>
        {t("Palm cannot download {name} for you.", { name: ask.name })} {tr(ask.manual)}
      </p>
      {maybe.length > 0 ? (
        <>
          <p>{t("A new download arrived, but Palm is not sure it is {name}. Is this it?", { name: ask.name })}</p>
          {maybe.map((f) => (
            <div key={f.path} className="row">
              <b className="path">{f.name}</b>
              <small>{size(f.size)}</small>
              <Button onClick={() => ask.answer({ path: f.path })}>{t("Install this file")}</Button>
            </div>
          ))}
        </>
      ) : opened ? (
        <p className="waiting" role="status">
          <Loader2 size={17} className="spin" /> {t("Press Download on the page. Palm installs the file as soon as it is in your Downloads folder.")}
        </p>
      ) : (
        <p>{t("Open its page and press Download there. Palm then finds the file in your Downloads folder, checks it and installs it.")}</p>
      )}
    </Modal>
  );
}

function Problem({ ask, first }: { ask: Ask; first: Review }) {
  const s = useStore();
  const [r, setR] = useState(first);
  // A second menu is the whole question: nothing to unfold first.
  const [more, setMore] = useState(onlyMenus(first));
  const [place, setPlace] = useState<Place>("auto");
  const { verdict, findings } = r.report;
  const serious = findings.filter((f) => f.level === "block" || f.level === "warn");
  const overlap = serious.filter((f) => OVERLAP.includes(f.title));
  const files = overlap.reduce((n, f) => n + f.files.length, 0);
  const owners = [...new Set(overlap.flatMap((f) => f.mods))];
  const pick = findings.some((f) => f.title === CHOOSE);
  const vise = serious.some((f) => f.fix === "vise");
  // Needs ViceHook, and VISE is not the fix already offered.
  const hook = !vise && serious.some((f) => f.fix === "vicehook");
  const only = serious[0];
  // Other mods and programs it needs, each with a way to get it.
  const depIds = [...new Set(serious.filter((f) => f.fix === "mods").flatMap((f) => f.mods))];
  const programs = [...new Set(findings.filter((f) => f.fix === "program").flatMap((f) => f.files))];
  const norm = (x: string) => x.toLowerCase().replace(/[^a-z0-9]/g, "");
  const listed = (id: string) => s.catalogue?.mods.find((m) => m.uid === `gta6mods:${id}` || m.uid === `gta6modsfr:${id}` || m.uid.endsWith(`/${id}`) || norm(m.name) === norm(id));
  const pageOf = (id: string) => (r.info.source === "gta6mods" ? `https://gta6-mods.io/mods/${encodeURIComponent(id)}` : r.info.page);
  const open = (url: string) => void s.attempt(() => api.openUrl(url));
  const others = serious.filter((f) => f.fix !== "mods" && f.fix !== "program");
  // Blocked only until the user says whether the game's own files may be replaced.
  const game = !pick && !vise && !hook && findings.some((f) => f.title === GAME && f.level === "block");
  const needs = !pick && !vise && !hook && !game && (depIds.length > 0 || programs.length > 0);
  // Other mod menus that are on: each can be switched off right here.
  const second = serious.filter((f) => f.title === MENU);
  const rivals = [
    ...second
      .flatMap((f) => f.mods)
      .map((name) => s.installed.find((m) => m.record.info.name === name && m.state !== "off" && m.state !== "fixed"))
      .filter((m) => !!m)
      .map((m) => ({ id: m.record.id, name: m.record.info.name, off: () => api.setEnabled(m.record.id, false) as Promise<unknown> })),
    // A menu that VISE or ViceHook brings is switched off by its own file.
    ...second.flatMap((f) => f.files).map((p) => ({ id: p, name: p.replace(/^.*[\\/]/, "").replace(/\.asi$/i, ""), off: () => api.toggleFile(p, false) as Promise<unknown> })),
  ];
  const turnOff = (x: (typeof rivals)[number]) =>
    void s.attempt(async () => {
      await x.off();
      await s.reload();
      const next = await api.choose(r.token, r.plan.variant, place, r.plan.replaceGame);
      // With nothing else to decide, the install goes on.
      if (next.report.verdict === "green") ask.answer({ token: next.token });
      else setR(next);
    }, t("{name} is off", { name: x.name }));
  const stop = () => ask.answer(null);
  const go = () => ask.answer({ token: r.token });
  const choose = (variant: string | null, p: Place) => {
    setPlace(p);
    void s.attempt(async () => setR(await api.choose(r.token, variant, p, r.plan.replaceGame)));
  };
  const answerGame = (yes: boolean) =>
    void s.attempt(async () => {
      const next = await api.choose(r.token, r.plan.variant, place, yes);
      const left = next.report.findings.filter((f) => (f.level === "block" || f.level === "warn") && f.title !== GAME);
      if (left.length) setR(next);
      else ask.answer({ token: next.token });
    });
  const Icon = verdict === "red" ? Ban : TriangleAlert;
  // Only a bare library leaves the loader open; folders in an archive already decide it.
  const bare =
    !r.plan.framework && r.plan.files.some((f) => /\.(asi|dll)$/i.test(f.src)) && !r.plan.files.some((f) => /(^|\/)(mods|plugins|scripts)\//i.test(f.src));

  const safety = serious.some((f) => f.security);
  const title = game ? t("This mod replaces game files") : overlap.length ? t("Potential conflict detected") : pick ? t("Which version do you want?") : vise ? t("This mod needs VISE") : hook ? t("This mod needs ViceHook") : needs ? (depIds.length ? t("This mod needs other mods") : t("This mod needs a program")) : safety ? t("Security check") : onlyMenus(r) ? tr(MENU) : t("Check this first");
  return (
    <Modal
      title={title}
      wide={more}
      onClose={stop}
      foot={
        <>
          <Button onClick={stop}>{game ? t("Cancel") : t("Cancel installation")}</Button>
          {serious.length > 0 && (
            <Button
              kind="quiet"
              onClick={() =>
                s.askAi({ tried: t("I tried to install {name} with Palm.", { name: ask.name }), mod: { ...r.info, version: r.version }, findings: serious })
              }
            >
              {t("Ask an AI")}
            </Button>
          )}
          {(vise || hook) && serious.every((f) => f.level !== "block" || ["mods", "vise", "vicehook"].includes(f.fix ?? "")) && (
            <Button kind="danger" onClick={go}>
              {t("Install without it")}
            </Button>
          )}
          {!vise && !hook && !needs && !game && !pick &&
            rivals.map((x) => (
              <Button key={x.id} kind="main" disabled={s.boot.runner?.running} onClick={() => turnOff(x)}>
                {t("Turn off {name} and install", { name: x.name })}
              </Button>
            ))}
          {vise ? (
            <Button kind="main" onClick={() => ask.answer("vise")}>
              {t("Install VISE too")}
            </Button>
          ) : hook ? (
            <Button kind="main" onClick={() => ask.answer({ dep: VICEHOOK, name: "ViceHook" })}>
              {t("Install ViceHook too")}
            </Button>
          ) : needs ? (
            <Button kind={depIds.length ? "danger" : "main"} onClick={go}>
              {depIds.length ? t("Install without them") : t("Install")}
            </Button>
          ) : game ? (
            <>
              {r.plan.files.length > 0 && <Button onClick={() => answerGame(false)}>{t("Install without them")}</Button>}
              <Button kind="main" onClick={() => answerGame(true)}>
                {t("Back up and replace")}
              </Button>
            </>
          ) : verdict === "green" ? (
            <Button kind="main" onClick={go}>
              {t("Install")}
            </Button>
          ) : !more && !pick ? (
            <Button kind="main" onClick={() => setMore(true)}>
              {t("See details")}
            </Button>
          ) : verdict === "yellow" ? (
            <Button kind={onlyMenus(r) ? "plain" : "danger"} onClick={go}>
              {onlyMenus(r) ? t("Keep both menus") : t("Install anyway")}
            </Button>
          ) : null}
        </>
      }
    >
      {pick || r.plan.variants.length > 0 ? (
        <label className="field">
          {t("{name} comes in several versions. Pick the one for your setup.", { name: ask.name })}
          <select value={r.plan.variant ?? "?"} onChange={(e) => choose(e.target.value, place)}>
            <option value="?" disabled>
              {t("Choose one")}
            </option>
            {r.plan.variants.map((v) => (
              <option key={v} value={v}>
                {v || t("Top folder")}
              </option>
            ))}
          </select>
        </label>
      ) : vise ? (
        s.boot.runner?.vise ? (
          // VISE is there, but a part is missing, off or too old.
          <Findings list={serious} />
        ) : (
          <p>{t("{name} is loaded by VISE, which you do not have yet. Palm can install both, VISE first.", { name: ask.name })}</p>
        )
      ) : hook ? (
        <p>{t("{name} links to ViceHook, which you do not have yet. Palm can install both, ViceHook first.", { name: ask.name })}</p>
      ) : needs ? (
        <div className="deps">
          {depIds.length > 0 && (
            <>
              <h3>{t("Mods it needs")}</h3>
              <p className="soft">{t("{name} will not load without these. Install them first, then Palm checks again.", { name: ask.name })}</p>
              <ul>
                {depIds.map((id) => {
                  const m = listed(id);
                  return (
                    <li key={id}>
                      <b>{m?.name ?? id}</b>
                      {m ? (
                        <Button kind="main" icon={<Download size={15} />} onClick={() => ask.answer({ dep: m.uid, name: m.name })}>
                          {t("Install dependency")}
                        </Button>
                      ) : (
                        <>
                          <small>{t("Not in Palm")}</small>
                          {pageOf(id) && (
                            <Button icon={<ExternalLink size={15} />} onClick={() => open(pageOf(id))}>
                              {t("Where to get it")}
                            </Button>
                          )}
                        </>
                      )}
                    </li>
                  );
                })}
              </ul>
            </>
          )}
          {programs.length > 0 && (
            <>
              <h3>{t("Programs you install yourself")}</h3>
              <p className="soft">{t("Palm did not install these programs. Set them up by hand from the author's download, following their instructions, only if you trust it.")}</p>
              <ul>
                {programs.map((p) => (
                  <li key={p}>
                    <b className="path">{p}</b>
                    {r.info.page ? (
                      <Button icon={<ExternalLink size={15} />} onClick={() => open(r.info.page)}>
                        {t("Where to get it")}
                      </Button>
                    ) : (
                      <small>{t("It is in this download. See its README.")}</small>
                    )}
                  </li>
                ))}
              </ul>
            </>
          )}
          {others.length > 0 && <p className="soft">{t("Also found: {list}.", { list: others.map((f) => tr(f.title)).join(", ") })}</p>}
        </div>
      ) : game ? (
        <>
          <p>{t("{name} swaps these files in your game folder for its own:", { name: ask.name })}</p>
          <ul className="paths">
            {r.plan.game.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
          <p>{t("Palm copies the originals first and puts them back when you uninstall the mod.")}</p>
          <p className="soft">{t("If the mod was made for another game version, the game may not start. A game update can also undo it.")}</p>
        </>
      ) : (
        <p>
          <b>{ask.name}:</b>{" "}
          {overlap.length ? (owners.length ? t("This mod may overwrite files used by another installed mod.") : t("This mod may overwrite files that are already there.")) : tr(only?.detail)}
        </p>
      )}
      {!pick && !vise && !hook && !game && !needs && verdict !== "green" && !onlyMenus(r) && (
        <dl className={`risk ${verdict}`}>
          {overlap.length > 0 ? (
            <>
              <dt>{t("Affected mod")}</dt>
              <dd>{owners.join(", ") || t("Not installed with Palm")}</dd>
              <dt>{t("Conflicting files")}</dt>
              <dd>{files}</dd>
            </>
          ) : (
            <>
              <dt>{t("Found")}</dt>
              <dd>{serious.map((f) => tr(f.title)).join(", ")}</dd>
            </>
          )}
          <dt>{t("Risk level")}</dt>
          <dd>
            <Icon size={15} /> {verdict === "red" ? t("High") : t("Medium")}
          </dd>
        </dl>
      )}
      {more && (
        <>
          <Findings list={serious} />
          {bare && verdict !== "red" && s.boot.runner?.vise && (
            <label className="field">
              {t("Load with")}
              <select value={place} onChange={(e) => choose(r.plan.variant, e.target.value as Place)}>
                <option value="auto">{t("Let Palm decide")}</option>
                <option value="native">{t("The runner (mods folder)")}</option>
                <option value="plugin">{t("VISE (plugins folder)")}</option>
              </select>
            </label>
          )}
          <details>
            <summary>
              {r.asset}: {tn(r.plan.files.length, "1 file", "{n} files")} ({size(r.plan.files.reduce((n, f) => n + f.size, 0))})
            </summary>
            <ul className="paths">
              {r.targets.map((t) => (
                <li key={t}>{t}</li>
              ))}
              {r.plan.skipped.map(([f, why]) => (
                <li key={f}>
                  {t("Left out: {file}.", { file: f })} {tr(why)}
                </li>
              ))}
            </ul>
          </details>
        </>
      )}
    </Modal>
  );
}
