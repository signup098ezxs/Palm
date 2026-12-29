import { useEffect, useState, type ReactNode } from "react";
import { Bug, Copy, ExternalLink, EyeOff, FolderOpen, ShieldAlert, Skull, UserCheck } from "lucide-react";
import { ago, api, day, versionText, pickFolder, pickLauncher, pickRunner, type Backup, type GitHub, type Settings } from "../api";
import { Button, Head, Link, Modal, Restart, Switch, Tabs, useStore } from "../ui";
import { MyReports } from "./Report";
import { en, t, tn, tr } from "../i18n";
import { Loaders } from "./Loaders";
import { Saves } from "./Saves";

const Line = ({ name, text, children }: { name: string; text?: ReactNode; children?: ReactNode }) => (
  <div className="set">
    <div>
      <b>{name}</b>
      {text && <small>{text}</small>}
    </div>
    <div className="row">{children}</div>
  </div>
);

/** The tabs, in order. Also read by quick search. */
export const SETTINGS: [id: string, name: string][] = [
  ["folders", en("Folders")],
  ["loaders", en("Foundations")],
  ["sources", en("Mod sources")],
  ["look", en("Look and sound")],
  ["behaviour", en("Behaviour")],
  ["saves", en("Game saves")],
  ["backups", en("Backups")],
  ["agents", en("AI agents")],
  ["about", en("About Palm")],
];
export const COLOURS = [
  ["sunset", en("Sunset")],
  ["ocean", en("Ocean")],
  ["orchid", en("Orchid")],
  ["palm", en("Palm leaf")],
  ["gold", en("Gold")],
  ["flamingo", en("Flamingo")],
  ["ember", en("Ember")],
  ["mint", en("Mint")],
  ["sky", en("Sky")],
  ["silver", en("Silver")],
];
const KEYS = [
  [en("Ctrl K"), en("Search for a mod, page or setting")],
  [en("Ctrl F"), en("Search on this page")],
  [en("Ctrl 1 to 5"), en("Go to a page")],
  [en("Ctrl I"), en("Your mods")],
  [en("Alt Left"), en("Back, like the Back button on a mouse")],
  [en("Left, Right"), en("Previous or next mod of the list you came from")],
];

type Ask = { title: string; text: string; go: string; run: () => Promise<unknown> };

/** Whether an AI agent may connect, how, and whether it may change mods. Off until the user turns it on. */
function Agents({ save }: { save: (p: Partial<Settings>) => Promise<boolean> }) {
  const s = useStore();
  const command = `"${s.boot.exe}" --mcp`;
  const config = JSON.stringify({ mcpServers: { palm: { command: s.boot.exe, args: ["--mcp"] } } }, null, 2);
  const copy = (text: string) => void s.attempt(() => navigator.clipboard.writeText(text), t("Copied"));
  return (
    <section className="panel">
      <h2>{t("AI agents")}</h2>
      <p className="soft">
        {t("An AI assistant that supports the Model Context Protocol (MCP) can work with Palm: search mods, read their checks, see your installed mods and find out why an install failed.")}
      </p>
      <Line name={t("Let AI agents connect")} text={t("Off: an agent can read and change nothing. What an agent reads goes to the company that runs it.")}>
        <Switch on={s.boot.settings.agentsOn} label={t("Let AI agents connect")} onChange={(v) => void save({ agentsOn: v })} />
      </Line>
      {s.boot.settings.agentsOn && (
        <>
      <Line
        name={t("AI agents may change mods")}
        text={t("Lets a connected agent install, update, switch and uninstall mods, with the same checks and backups as your own clicks. It can never install past a conflict.")}
      >
        <Switch on={s.boot.settings.agentsMayChange} label={t("AI agents may change mods")} onChange={(v) => void save({ agentsMayChange: v })} />
      </Line>
      <Line name={t("Command")} text={<span className="path">{command}</span>}>
        <Button icon={<Copy size={15} />} onClick={() => copy(command)}>
          {t("Copy")}
        </Button>
      </Line>
      <Line name={t("For an MCP client's settings")} text={t("Paste this where your assistant lists its MCP servers, often a file named like mcp.json.")}>
        <Button icon={<Copy size={15} />} onClick={() => copy(config)}>
          {t("Copy")}
        </Button>
      </Line>
      <pre className="log snippet">{config}</pre>
      <p className="soft">
        {t("Scripts run the same tools with JSON output:")} <span className="path">palm.exe --json</span> {t("lists them,")} <span className="path">palm.exe --json status</span> {t("runs one.")}
      </p>
        </>
      )}
    </section>
  );
}

const TOKEN_PAGE = "https://github.com/settings/personal-access-tokens/new";

/** Optional: signed in, GitHub answers 5,000 requests an hour instead of 60. */
function GitHubSignIn() {
  const s = useStore();
  const [gh, setGh] = useState<GitHub | null>(null);
  const [token, setToken] = useState("");
  const [code, setCode] = useState<{ userCode: string; uri: string } | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => void api.github().then(setGh, () => {}), [s.tick]);
  if (!gh) return null;
  const signIn = async () => {
    setBusy(true);
    await s.attempt(async () => {
      const g = await api.githubSignIn(token);
      setGh(g);
      setToken("");
      s.toast(t("Signed in to GitHub as {login}", { login: g.login ?? "" }));
    });
    setBusy(false);
  };
  const device = async () => {
    await s.attempt(async () => {
      const c = await api.githubDeviceStart();
      setCode(c);
      await api.openUrl(c.uri);
      const g = await api.githubDeviceWait();
      setGh(g);
      s.toast(t("Signed in to GitHub as {login}", { login: g.login ?? "" }));
    });
    setCode(null);
  };
  return (
    <>
      <Line
        name={t("GitHub sign-in")}
        text={
          <>
            {gh.login
              ? t("Signed in as {login}. GitHub now allows 5,000 requests an hour instead of 60.", { login: gh.login })
              : t("Optional. GitHub allows Palm 60 requests an hour without it, 5,000 with it. Palm only reads public data.")}{" "}
            {t("The token is kept in the Windows Credential Manager, not in Palm's settings.")}
            {gh.dropped && <span className="bad-text"> {tr("GitHub no longer accepts your sign-in, so Palm signed you out. Sign in again in Settings, Mod sources.")}</span>}
          </>
        }
      >
        {gh.login ? (
          <Button onClick={() => void s.attempt(async () => setGh(await api.githubSignOut()), t("Signed out of GitHub"))}>{t("Sign out")}</Button>
        ) : (
          gh.device &&
          !code && (
            <Button kind="main" icon={<ExternalLink size={15} />} onClick={() => void device()}>
              {t("Sign in with GitHub")}
            </Button>
          )
        )}
      </Line>
      {code && (
        <Line name={t("Enter this code on GitHub")} text={t("GitHub's page opened in your browser. Palm signs in by itself once you have entered the code there.")}>
          <kbd className="code">{code.userCode}</kbd>
          <Button icon={<Copy size={15} />} onClick={() => void s.attempt(() => navigator.clipboard.writeText(code.userCode), t("Copied"))}>
            {t("Copy")}
          </Button>
          <Button kind="quiet" onClick={() => void api.githubDeviceCancel()}>
            {t("Cancel")}
          </Button>
        </Line>
      )}
      {!gh.login && !code && (
        <Line
          name={t("Sign in with a token")}
          text={
            <>
              {t("A token without any permission is enough.")} <Link url={TOKEN_PAGE}>{t("Create one on GitHub")}</Link>
            </>
          }
        >
          <input
            type="password"
            value={token}
            autoComplete="off"
            spellCheck={false}
            placeholder={t("Paste the token")}
            aria-label={t("GitHub token")}
            onChange={(e) => setToken(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && token.trim() && void signIn()}
          />
          <Button busy={busy} disabled={!token.trim()} onClick={() => void signIn()}>
            {t("Sign in")}
          </Button>
        </Line>
      )}
    </>
  );
}

export function SettingsPage() {
  const s = useStore();
  const set = s.boot.settings;
  const view = s.views.settings ?? "folders";
  const [backups, setBackups] = useState<Backup[]>([]);
  const [log, setLog] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [danger, setDanger] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void api.backups().then(setBackups);
  }, [s.tick]);

  const save = async (p: Partial<Settings>) => {
    const ok = await s.attempt(async () => s.setBoot(await api.saveSettings({ ...set, ...p })));
    if (ok) await s.reload();
    return ok;
  };
  /** Discover lists mods that are only a program while they are allowed. */
  const programs = async (allowPrograms: boolean) => {
    if (await save({ allowPrograms })) void s.refreshCatalogue(false);
  };
  const folder = async (title: string, k: "modsDir" | "gameDir" | "downloadDir") => {
    const p = await pickFolder(title);
    if (p) await save({ [k]: p });
  };
  const toggle = (k: "reduceMotion" | "sounds" | "refreshOnStart" | "deleteAfterInstall" | "startupNotice" | "loadersByHand" | "fetchLoaders" | "pagesInBrowser", name: string, text?: string) => (
    <Line name={name} text={text}>
      <Switch on={set[k]} label={name} onChange={(v) => void save({ [k]: v })} />
    </Line>
  );

  return (
    <>
      <Head title={t("Settings")} />
      <Tabs label={t("Settings")} value={view} onChange={(v) => s.setView("settings", v)} items={SETTINGS.map(([id, name]) => [id, t(name)])} />
      {view === "folders" && (
        <section className="panel">
          <h2>{t("Folders")}</h2>
          <p className="soft">{t("Palm doesn't include or download GTA VI. Supply your own game files, then set your folders so Palm knows where to install mods.")}</p>
          <Line
            name={s.boot.runner ? t("Runner: {name}", { name: s.boot.runner.name }) : t("Runner")}
            text={
              <>
                <span className="path">{set.runnerExe ?? t("Not set")}</span>.{" "}
                {t("Palm installs mods here. Choosing another one, such as Shadder's engine, keeps this one in the list below.")}
              </>
            }
          >
            {s.boot.runnerError && <span className="bad-text">{tr(s.boot.runnerError)}</span>}
            <Button onClick={() => void pickRunner().then((p) => (p ? save({ runnerExe: p }) : false))}>{t("Choose another")}</Button>
          </Line>
          {s.boot.targets
            .filter((x) => !x.current)
            .map((x) => (
              <Line key={x.exe} name={t("Also set up: {name}", { name: x.name })} text={<><span className="path">{x.exe}</span>. {tn(x.mods, "1 mod tracked there.", "{n} mods tracked there.")}</>}>
                <Button kind="quiet" onClick={() => void s.attempt(async () => s.setBoot(await api.forgetTarget(x.exe)), t("{name} removed from the list. Its mods stay.", { name: x.name }))}>
                  {t("Remove from list")}
                </Button>
                <Button onClick={() => void s.useRunner(x.exe)}>{t("Use {name}", { name: x.name })}</Button>
              </Line>
            ))}
          <Line
            name={t("Game folder")}
            text={
              <>
                <span className="path">{set.gameDir ?? t("Not set")}</span>. {t("Changed only when you let a mod replace game files.")}
              </>
            }
          >
            {s.boot.gameError && <span className="bad-text">{tr(s.boot.gameError)}</span>}
            <Button onClick={() => void folder(t("Choose your GTA VI folder"), "gameDir")}>{t("Change")}</Button>
          </Line>
          <Line
            name={t("Launcher")}
            text={
              s.boot.launcher ? (
                <>
                  <span className="path">{s.boot.launcher.path}</span>.{" "}
                  {s.boot.launcher.direct ? t("Play starts the game with its saved settings.") : t("Palm opens it and you press Play there.")}
                </>
              ) : (
                t("Not set. Choose the program you start the game with, so Palm can open it for you.")
              )
            }
          >
            {set.launcherExe && (
              <Button kind="quiet" onClick={() => void save({ launcherExe: null })}>
                {t("Find it for me")}
              </Button>
            )}
            <Button onClick={() => void pickLauncher().then((p) => (p ? save({ launcherExe: p }) : false))}>{t("Change")}</Button>
          </Line>
          <Line
            name={t("Separate mods folder")}
            text={
              set.modsDir ? (
                <span className="path">{set.modsDir}</span>
              ) : (
                t("Only needed if you set one in your runner too. Otherwise the runner's own mods folder is used.")
              )
            }
          >
            {set.modsDir && (
              <Button kind="quiet" onClick={() => void save({ modsDir: null })}>
                {t("Use the runner's own")}
              </Button>
            )}
            <Button onClick={() => void folder(t("Choose your mods folder"), "modsDir")}>{t("Change")}</Button>
          </Line>
          <Line name={t("Download folder")} text={<span className="path">{set.downloadDir}</span>}>
            <Button onClick={() => void folder(t("Choose a download folder"), "downloadDir")}>{t("Change")}</Button>
          </Line>
          <Line name={t("Search again")} text={t("Look for your runner and your game on every drive.")}>
            <Button onClick={() => void save({ onboarded: false })}>{t("Open setup")}</Button>
          </Line>
        </section>
      )}

      {view === "loaders" && (
        <section className="panel">
          <h2>{s.boot.runner ? t("Foundations in {name}", { name: s.boot.runner.name }) : t("Foundations")}</h2>
          <p className="soft">{t("Most mods run on VISE or ViceHook. Both can be installed side by side.")}</p>
          <Loaders />
          {toggle("loadersByHand", t("Update VISE and ViceHook only on their own button"), t("Update all leaves them out, because a new loader can break mods that worked before."))}
          {toggle("fetchLoaders", t("Get a missing VISE or ViceHook with the mod that needs it"), t("Without this, Palm asks before it installs one."))}
        </section>
      )}

      {view === "sources" && (
        <section className="panel">
          <h2>{t("Mod sources")}</h2>
          <p className="soft">
            {t("Palm uses only sites with real GTA VI mods, last checked by hand on {date}. A mod appears in Discover once Palm has found that it is for GTA VI and has a file to install.", { date: day(s.boot.sources[0].checked) })}
          </p>
          {s.boot.sources.map((x) => {
            const state = s.catalogue?.sources.find((i) => i.id === x.id);
            return (
              <Line
                key={x.id}
                name={x.name}
                text={
                  <>
                    {tr(x.access)} <Link url={x.home}>{t("Visit site")}</Link>
                    {state?.fetchedAt ? `. ${t("{n} mods, read {when}.", { n: state.count, when: ago(state.fetchedAt) })}` : ""}
                  </>
                }
              >
                <Switch
                  on={x.optional ? set.sourcesOn.includes(x.id) : !set.sourcesOff.includes(x.id)}
                  label={t("Use {name}", { name: x.name })}
                  onChange={async (on) => {
                    // Each list names the sources that differ from how they start out.
                    const list = x.optional ? "sourcesOn" : "sourcesOff";
                    const rest = set[list].filter((i) => i !== x.id);
                    if (await save({ [list]: on === !!x.optional ? [...rest, x.id] : rest })) await s.refreshCatalogue(false);
                  }}
                />
              </Line>
            );
          })}
          {toggle("pagesInBrowser", t("Open mod pages in my browser"), t("For sites that let only people download. Your browser can translate the page. Palm then takes the file from your Downloads folder."))}
          <GitHubSignIn />
          <Line name={t("Saved listings and pictures")} text={t("Palm keeps these so it asks each site as little as possible.")}>
            <Button onClick={() => void s.attempt(api.clearCache, t("Cleared"))}>{t("Clear")}</Button>
          </Line>
        </section>
      )}

      {view === "look" && (
        <section className="panel">
          <h2>{t("Look and sound")}</h2>
          <Line name={t("Language")} text={t("Automatic follows the Windows language.")}>
            <select value={set.language} onChange={(e) => void save({ language: e.target.value as Settings["language"] })} aria-label={t("Language")}>
              <option value="auto">{t("Automatic")}</option>
              <option value="en">English</option>
              <option value="de">Deutsch</option>
              <option value="zh">中文</option>
              <option value="pt">Português (Brasil)</option>
            </select>
          </Line>
          <Line name={t("Colours")}>
            <div className="chips" role="group" aria-label={t("Colours")}>
              {COLOURS.map(([id, name]) => (
                <button
                  key={id}
                  type="button"
                  className="swatch"
                  data-accent={id}
                  aria-pressed={set.accent === id}
                  onClick={() => void save({ accent: id })}
                >
                  {t(name)}
                </button>
              ))}
            </div>
          </Line>
          {toggle("sounds", t("Interface sounds"))}
          {toggle("reduceMotion", t("Reduce motion"))}
        </section>
      )}

      {view === "behaviour" && (
        <section className="panel">
          <h2>{t("Behaviour")}</h2>
          <Line name={t("Open Palm on")}>
            <select value={set.startPage} onChange={(e) => void save({ startPage: e.target.value })} aria-label={t("Start page")}>
              <option value="home">{t("Home")}</option>
              <option value="discover">{t("Discover")}</option>
              <option value="installed">{t("Your mods")}</option>
            </select>
          </Line>
          {toggle("refreshOnStart", t("Check installed mods for updates at start"))}
          {toggle("startupNotice", t("Show the game files notice at start"), t("Palm does not include GTA VI. You supply your own game files."))}
          {toggle("deleteAfterInstall", t("Delete the download after installing"))}
          <Line
            name={t("Block programs (.exe) that come with mods")}
            text={
              set.allowPrograms ? (
                <b className="bad-text">{t("Blocking is off. This is not safe: a program from a mod can harm your PC. Turn it back on.")}</b>
              ) : (
                t("Recommended. When a mod brings a program, Palm asks whether to install the mod with or without it. VISE and ViceHook are not affected.")
              )
            }
          >
            <Switch on={!set.allowPrograms} label={t("Block programs (.exe) that come with mods")} onChange={(v) => (v ? void programs(false) : setDanger(true))} />
          </Line>
          {!set.allowPrograms &&
            set.allowedPrograms.map((a) => (
              <Line key={a.uid} name={a.name} text={a.without ? t("Palm leaves the program out of this mod.") : t("You allowed the program in this mod.")}>
                <Button onClick={() => void save({ allowedPrograms: set.allowedPrograms.filter((x) => x.uid !== a.uid) })}>{a.without ? t("Ask me again") : t("Block it again")}</Button>
              </Line>
            ))}
        </section>
      )}

      {view === "saves" && <Saves />}

      {view === "backups" && (
        <section className="panel">
          <h2>{t("Backups")}</h2>
          <p className="soft">{t("Palm copies every file before it replaces or removes it.")}</p>
          <Line name={t("Keep backups for")} text={t("Originals that an installed mod replaced are always kept.")}>
            <select
              value={set.backupDays}
              onChange={(e) => void save({ backupDays: Number(e.target.value) })}
              aria-label={t("Keep backups for")}
            >
              <option value={0}>{t("Until I delete them")}</option>
              <option value={30}>{t("{n} days", { n: 30 })}</option>
              <option value={90}>{t("{n} days", { n: 90 })}</option>
            </select>
            <Button
              disabled={!backups.length}
              onClick={() =>
                setAsk({
                  title: t("Delete old backups?"),
                  text: t("You will no longer be able to undo past updates and uninstalls. Originals that installed mods still need are kept. This cannot be undone."),
                  go: t("Delete backups"),
                  run: async () => {
                    const n = await api.purge(0);
                    s.toast(tn(n, "1 backup deleted", "{n} backups deleted"));
                    await s.reload();
                  },
                })
              }
            >
              {t("Delete all")}
            </Button>
          </Line>
          {backups.map((b) => (
            <Line key={b.id} name={tr(b.label)} text={`${day(b.at)}, ${tn(b.files.length, "1 file", "{n} files")}`}>
              {b.record ? (
                <Button
                  disabled={s.boot.runner?.running}
                  onClick={() =>
                    setAsk({
                      title: t('Undo "{label}"?', { label: tr(b.label) }),
                      text: t("Palm puts these files back the way they were. What is there now is backed up first."),
                      go: t("Undo"),
                      run: async () => {
                        await api.restore(b.id);
                        s.toast(t("Put back"));
                        await s.reload();
                      },
                    })
                  }
                >
                  {t("Undo")}
                </Button>
              ) : (
                <small>{t("Originals. Uninstall the mod to put them back.")}</small>
              )}
            </Line>
          ))}
        </section>
      )}

      {view === "agents" && <Agents save={save} />}

      {view === "about" && (
        <section className="panel">
          <h2>Palm {versionText(s.boot)}</h2>
          <Line name={t("Update Palm automatically")} text={t("Checked when Palm starts. New versions come from Palm's own GitHub releases. A Palm two or more releases behind must be updated, even with this off.")}>
            <Button
              onClick={() =>
                void s.attempt(async () => {
                  const v = (await api.appUpdate())?.version ?? null;
                  s.setPalmUpdate(v);
                  s.toast(v ? t("Palm {version} is ready to install", { version: v }) : t("You have the newest version"));
                })
              }
            >
              {t("Check now")}
            </Button>
            <Switch on={set.autoUpdate} label={t("Update Palm automatically")} onChange={(v) => void save({ autoUpdate: v })} />
          </Line>
          {s.boot.repo && (
            <Line name={t("Source code")} text={<span className="path">{s.boot.repo}</span>}>
              <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(s.boot.repo))}>
                {t("Source code")}
              </Button>
            </Line>
          )}
          <Line name={t("Report a problem")} text={t("Palm adds its log and your setup. You see all of it first, and nothing is sent without your yes.")}>
            <Button kind="main" icon={<Bug size={15} />} onClick={() => s.report()}>
              {t("Report a problem")}
            </Button>
          </Line>
          <Line name={t("Send crash reports")} text={t("When the game or Palm crashes, Palm sends a report to its developer by itself. Off unless you said yes.")}>
            <Switch on={set.crashReports === true} label={t("Send crash reports")} onChange={(v) => void save({ crashReports: v })} />
          </Line>
          <MyReports onError={(e) => s.toast(e, true)} />
          <Line name={t("Log and diagnostics")} text={t("For reporting a problem. Your user folder name is left out of the diagnostics text.")}>
            <Button onClick={() => void api.log().then(setLog)}>{t("View log")}</Button>
            <Button
              icon={<Copy size={15} />}
              onClick={() => void s.attempt(async () => navigator.clipboard.writeText(await api.diagnostics()), t("Copied"))}
            >
              {t("Copy diagnostics")}
            </Button>
            <Button icon={<FolderOpen size={15} />} onClick={() => void s.attempt(() => api.reveal(s.boot.dataDir))}>
              {t("Data folder")}
            </Button>
          </Line>
          <h2>{t("Keyboard")}</h2>
          <dl className="facts">
            {KEYS.map(([k, what]) => (
              <div key={k}>
                <dt>
                  <kbd>{t(k)}</kbd>
                </dt>
                <dd>{t(what)}</dd>
              </div>
            ))}
          </dl>
          <p className="soft">{t("You can also drop a mod file anywhere on Palm to install it.")}</p>
        </section>
      )}

      <Restart />
      {log !== null && (
        <Modal wide title={t("Log")} onClose={() => setLog(null)}>
          <pre className="log">{log || t("Empty")}</pre>
        </Modal>
      )}
      {danger && (
        <Modal
          wide
          title={t("Turn off program blocking?")}
          onClose={() => setDanger(false)}
          foot={
            <>
              <Button
                kind="danger"
                onClick={() => {
                  setDanger(false);
                  void programs(true);
                }}
              >
                {t("Turn it off anyway")}
              </Button>
              <Button kind="main" data-focus onClick={() => setDanger(false)}>
                {t("Keep blocking on")}
              </Button>
            </>
          }
        >
          <div className="unsafe">
            <div className="unsafe-top">
              <i aria-hidden />
              <ShieldAlert size={54} strokeWidth={1.6} aria-hidden />
              <strong>{t("This is not safe")}</strong>
              <p>{t("You should not do this. It is strongly not recommended.")}</p>
            </div>
            <ul>
              <li>
                <Skull size={20} aria-hidden />
                <b>{t("It can do anything")}</b>
                <span>{t("A program (.exe) can steal passwords, delete your files or install a virus.")}</span>
              </li>
              <li>
                <EyeOff size={20} aria-hidden />
                <b>{t("Palm cannot check it")}</b>
                <span>{t("Nobody can promise it is safe. Good reviews and many downloads prove nothing.")}</span>
              </li>
              <li>
                <UserCheck size={20} aria-hidden />
                <b>{t("Only for authors you trust")}</b>
                <span>{t("This exists for the few mods that are programs and really are safe.")}</span>
              </li>
            </ul>
            <p>{t("Palm installs and updates these programs with their mods, but never starts one. You or the mod can, at your own risk.")}</p>
          </div>
        </Modal>
      )}
      {ask && (
        <Modal
          title={ask.title}
          locked={busy}
          onClose={() => setAsk(null)}
          foot={
            <>
              <Button disabled={busy} onClick={() => setAsk(null)}>
                {t("Cancel")}
              </Button>
              <Button
                kind="main"
                busy={busy}
                onClick={async () => {
                  setBusy(true);
                  const ok = await s.attempt(ask.run);
                  setBusy(false);
                  if (ok) setAsk(null);
                }}
              >
                {ask.go}
              </Button>
            </>
          }
        >
          <p>{ask.text}</p>
        </Modal>
      )}
    </>
  );
}
