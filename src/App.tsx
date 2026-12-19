import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Check, Compass, Cpu, Download, House, ScrollText, Layers, Minus, Play, Search, Settings as Gear, Square, TriangleAlert, X } from "lucide-react";
import { api, MOD_FILES, pickLauncher, type Boot, type Catalogue, type Installed, type Item, type Updates } from "./api";
import { useInstaller } from "./install";
import { play, setSounds } from "./sound";
import { Button, Ctx, playLabel, type Page, type Store } from "./ui";
import logo from "./logo.svg";
import { Home } from "./pages/Home";
import { Discover } from "./pages/Discover";
import { Details } from "./pages/Details";
import { InstalledPage } from "./pages/Installed";
import { Downloads } from "./pages/Downloads";
import { SettingsPage } from "./pages/Settings";
import { Setup } from "./pages/Setup";
import { AskDialog } from "./pages/Ask";
import { Finder } from "./pages/Finder";
import { Notes } from "./pages/Notes";
import { Legal } from "./pages/Legal";
import { Runners } from "./pages/Runners";

const NAV: [Page, string, typeof House][] = [
  ["home", "Home", House],
  ["discover", "Discover", Compass],
  ["downloads", "Downloads", Download],
  ["runners", "Runners", Cpu],
  ["settings", "Settings", Gear],
];

function Titlebar() {
  const w = getCurrentWindow();
  return (
    <div className="titlebar" data-tauri-drag-region>
      <span data-tauri-drag-region>Palm</span>
      <button type="button" aria-label="Minimise" onClick={() => void w.minimize()}>
        <Minus size={15} />
      </button>
      <button type="button" aria-label="Maximise or restore" onClick={() => void w.toggleMaximize()}>
        <Square size={12} />
      </button>
      <button type="button" className="close" aria-label="Close" onClick={() => void w.close()}>
        <X size={16} />
      </button>
    </div>
  );
}

export function App() {
  const [boot, setBoot] = useState<Boot | null>(null);
  const [fatal, setFatal] = useState("");
  const [catalogue, setCatalogue] = useState<Catalogue | null>(null);
  const [loading, setLoading] = useState(false);
  const [installed, setInstalled] = useState<Installed[]>([]);
  const [updates, setUpdates] = useState<Updates | null>(null);
  const [items, setItems] = useState<Item[]>([]);
  const [page, setPage] = useState<Page>("home");
  // The mods opened one from another, so Back goes to the one before.
  const [trail, setTrail] = useState<string[]>([]);
  const mod = trail.at(-1) ?? null;
  const [views, setViews] = useState<Store["views"]>({});
  const [finding, setFinding] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [starting, setStarting] = useState(false);
  const [tick, setTick] = useState(0);
  const [toasts, setToasts] = useState<{ id: number; text: string; bad?: boolean; leaving?: boolean }[]>([]);
  const [palmUpdate, setPalmUpdate] = useState<string | null>(null);
  const [notes, setNotes] = useState<"update" | "asked" | null>(null);
  const [legal, setLegal] = useState(false);
  const [updating, setUpdating] = useState(false);
  const main = useRef<HTMLElement>(null);
  // How far each screen was scrolled when a mod was opened from it, so Back lands on the same spot.
  const scrolled = useRef<Record<string, number>>({});

  const dismiss = (id: number) => {
    setToasts((t) => t.map((x) => (x.id === id ? { ...x, leaving: true } : x)));
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), 220);
  };
  const toast = useCallback((text: string, bad?: boolean) => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-2), { id, text, bad }]);
    setTimeout(() => dismiss(id), bad ? 9000 : 4000);
  }, []);

  const attempt = useCallback<Store["attempt"]>(
    async (f, done) => {
      try {
        await f();
        if (done) toast(done);
        return true;
      } catch (e) {
        toast(String(e), true);
        return false;
      }
    },
    [toast],
  );

  const reload = useCallback(async () => {
    await attempt(async () => {
      const [b, i] = await Promise.all([api.boot(), api.installed()]);
      setBoot(b);
      setInstalled(i);
      setTick((t) => t + 1);
    });
  }, [attempt]);

  const refreshCatalogue = useCallback(
    async (fresh: boolean) => {
      setLoading(true);
      await attempt(async () => setCatalogue(await api.catalogue(fresh)));
      setLoading(false);
      // New and changed listings are checked in the background; they appear once they pass.
      void api.verifyListings().then(async (changed) => changed && setCatalogue(await api.catalogue(false)), () => {});
      // Installed mods show current test results, which just changed.
      await attempt(async () => setInstalled(await api.installed()));
    },
    [attempt],
  );

  const installedNow = useCallback(
    async (name: string) => {
      toast(`${name} is installed`);
      await reload();
    },
    [toast, reload],
  );
  const fail = useCallback((text: string) => toast(text, true), [toast]);
  const { jobs, ask, install, onDownloads } = useInstaller(installedNow, fail);

  // A soft click for the buttons that matter, wherever they are.
  useEffect(() => {
    const on = (e: MouseEvent) => (e.target as Element).closest?.(".btn.main:enabled, button.get, .switch:enabled") && play("click");
    document.addEventListener("click", on);
    return () => document.removeEventListener("click", on);
  }, []);

  useEffect(() => {
    api
      .boot()
      .then(async (b) => {
        // Before the first screen, so it never claims that nothing is installed.
        await api.installed().then(setInstalled, () => {});
        setBoot(b);
        if (b.settings.startupNotice) setLegal(true);
        if (b.showNotes) setNotes("update");
        if (b.settings.startPage === "installed" || NAV.some(([id]) => id === b.settings.startPage)) setPage(b.settings.startPage as Page);
        void refreshCatalogue(false).then(() => {
          if (b.settings.refreshOnStart && b.settings.onboarded) void api.checkUpdates().then(setUpdates, () => {});
        });
      })
      .catch((e) => setFatal(String(e)));
    void api.downloads().then(setItems);
    const off = listen<Item[]>("downloads", (e) => {
      setItems(e.payload);
      onDownloads(e.payload);
    });
    return () => void off.then((f) => f());
  }, [refreshCatalogue, onDownloads]);

  const updatePalm = useCallback(async () => {
    setUpdating(true);
    // On success the installer closes Palm, so coming back here means it did not work.
    await attempt(() => api.installAppUpdate());
    setUpdating(false);
  }, [attempt]);
  // At start a new version installs right away. One found later waits for a click.
  const auto = boot?.settings.autoUpdate;
  useEffect(() => {
    if (!auto) return;
    const check = (first: boolean) =>
      api.appUpdate().then(
        (v) => {
          setPalmUpdate(v);
          if (v && first) void updatePalm();
        },
        () => {}, // offline, or a copy that was not installed
      );
    void check(performance.now() < 20_000);
    const t = setInterval(() => void check(false), 4 * 3600_000);
    return () => clearInterval(t);
  }, [auto, updatePalm]);

  // Vodka may have been started, or mods changed, while another window was in front.
  useEffect(() => {
    const back = () => void reload();
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  }, [reload]);

  useEffect(() => {
    if (!boot) return;
    document.documentElement.dataset.accent = boot.settings.accent;
    setSounds(boot.settings.sounds);
    document.documentElement.dataset.still = String(boot.settings.reduceMotion);
  }, [boot]);

  useLayoutEffect(() => void main.current?.scrollTo(0, scrolled.current[mod ?? page] ?? 0), [page, mod]);

  const playGame = useCallback(async () => {
    if (!boot) return;
    const { launcher, settings } = boot;
    if (!launcher) {
      const p = await pickLauncher();
      if (p) await attempt(async () => setBoot(await api.saveSettings({ ...settings, launcherExe: p })), "Launcher set");
      return;
    }
    setStarting(true);
    const ok = await attempt(api.startGame, launcher.direct ? "Starting the game" : `Opening ${launcher.name}. Press Play there.`);
    // The launcher needs a moment before anything can be seen of it.
    setTimeout(() => {
      setStarting(false);
      void reload();
    }, ok ? 6000 : 0);
  }, [boot, attempt, reload]);

  // An update found earlier no longer counts once the mod is at that version, however it got there.
  const live = useMemo(() => {
    if (!updates) return null;
    const bare = (v: string | null) => (v ?? "").replace(/^v/i, "");
    const left = Object.entries(updates.updates).filter(([id, u]) => !installed.some((i) => i.record.id === id && bare(i.record.version) === bare(u.tag)));
    return { ...updates, updates: Object.fromEntries(left) };
  }, [updates, installed]);

  const store = useMemo<Store | null>(
    () =>
      boot && {
        boot, setBoot, setPalmUpdate, catalogue, loading, refreshCatalogue, installed, updates: live, reload, tick, items, page, jobs, toast, attempt,
        install: (t) => void install(t),
        checkUpdates: async () => {
          await attempt(async () => {
            const u = await api.checkUpdates();
            setUpdates(u);
            const n = Object.keys(u.updates).length;
            toast(u.errors.length ? `Could not check: ${u.errors.join("; ")}` : n ? `${n} ${n === 1 ? "update" : "updates"} available` : "No updates found", u.errors.length > 0);
          });
        },
        views,
        setView: (p, v) => setViews((all) => ({ ...all, [p]: v })),
        go: (p, v) => {
          scrolled.current = {}; // a page opened from the menu starts at the top
          setTrail([]);
          setPage(p);
          if (v) setViews((all) => ({ ...all, [p]: v }));
        },
        openMod: (uid) => {
          if (uid === mod) return;
          scrolled.current[mod ?? page] = main.current?.scrollTop ?? 0;
          delete scrolled.current[uid]; // and so does a mod
          setTrail((t) => [...t, uid]);
        },
        playGame: () => void playGame(),
        useRunner: async (exe) => {
          if (await attempt(async () => setBoot(await api.saveSettings({ ...boot.settings, runnerExe: exe })))) await reload();
        },
        starting,
      },
    [views, playGame, starting, boot, catalogue, loading, refreshCatalogue, installed, live, reload, tick, items, page, mod, jobs, install, toast, attempt],
  );

  // Read through a ref, so the listeners below are set up once.
  const now = useRef(store);
  now.current = store;
  useEffect(() => {
    const ready = () => now.current?.boot.settings.onboarded && !document.querySelector("dialog[open]");
    const key = (e: KeyboardEvent) => {
      if (e.altKey && e.key === "ArrowLeft") return ready() && setTrail((t) => t.slice(0, -1));
      if (!e.ctrlKey || e.altKey || e.shiftKey) return;
      const k = e.key.toLowerCase();
      const to = k === "i" ? (["installed"] as const) : NAV[Number(k) - 1];
      if (k !== "k" && k !== "f" && !to) return;
      e.preventDefault();
      if (!ready()) return;
      const box = document.querySelector<HTMLInputElement>("main .search input");
      if (to) now.current!.go(to[0]);
      else if (k === "f" && box) box.select();
      else setFinding(true);
    };
    document.addEventListener("keydown", key);
    const off = getCurrentWindow().onDragDropEvent(({ payload: p }) => {
      if (p.type === "over") return;
      setDragging(p.type === "enter" && !!ready());
      const s = now.current;
      if (p.type !== "drop" || !s || !ready()) return;
      const name = (f: string) => f.replace(/^.*[\\/]/, "");
      const good = p.paths.filter((f) => MOD_FILES.includes(f.split(".").at(-1)!.toLowerCase()));
      if (!good.length) return s.toast(`Drop a mod file: ${MOD_FILES.join(", ")}`, true);
      if (!s.boot.runner) {
        s.toast("Set your Vodka folder first, so Palm knows where to install mods.", true);
        return s.go("settings", "folders");
      }
      s.go("installed", "all");
      good.forEach((f) => s.install({ key: f, name: name(f), from: { file: f } }));
    });
    return () => {
      document.removeEventListener("keydown", key);
      void off.then((f) => f());
    };
  }, []);

  if (fatal) return <div className="fatal">Palm could not start: {fatal}</div>;
  if (!store || !boot) return <Titlebar />;

  const active = items.filter((i) => i.state === "active" || i.state === "queued").length;
  const count: Partial<Record<Page, number>> = { downloads: active, installed: installed.filter((m) => live?.updates[m.record.id]).length };

  return (
    <Ctx.Provider value={store}>
      <Titlebar />
      {!boot.settings.onboarded ? (
        <Setup />
      ) : (
        <div className="shell" data-page={mod ? "details" : page}>
          <nav aria-label="Main">
            <div className="brand">
              <img src={logo} alt="" width={34} height={34} />
              <div>
                <b>Palm</b>
                <small aria-live="polite">{boot.runner ? `Managing ${boot.runner.name}` : "No runner set"}</small>
              </div>
            </div>
            {NAV.map(([id, name, Icon]) => (
              <button key={id} type="button" aria-current={page === id ? "page" : undefined} onClick={() => {
                  if (page !== id || mod) play("nav");
                  store.go(id);
                }}>
                <Icon size={19} />
                <span>{name}</span>
                {!!count[id] && <i aria-label={`${count[id]} waiting`}>{count[id]}</i>}
              </button>
            ))}
            <button type="button" onClick={() => setFinding(true)}>
              <Search size={19} />
              <span>Search</span>
              <kbd>Ctrl K</kbd>
            </button>
            <div className="push" />
            {palmUpdate && !updating && (
              <button type="button" className="fresh" onClick={() => void updatePalm()}>
                <Download size={19} />
                <span>Update to {palmUpdate}</span>
              </button>
            )}
            {boot.runner && !boot.runner.custom && (page !== "home" || mod) && (
              <Button kind="main" icon={<Play size={15} fill="currentColor" />} busy={starting} disabled={boot.runner.running} onClick={store.playGame}>
                <span>{playLabel(boot)}</span>
              </Button>
            )}
            <button
              type="button"
              className="mine-btn"
              aria-current={page === "installed" && !mod ? "page" : undefined}
              title="Your installed mods: switch on or off, update, uninstall (Ctrl I)"
              onClick={() => {
                if (page !== "installed" || mod) play("nav");
                store.go("installed");
              }}
            >
              <Layers size={17} />
              <span>
                Your mods <small>{installed.length}</small>
              </span>
              {!!count.installed && <i aria-label={`${count.installed} updates waiting`}>{count.installed}</i>}
            </button>
            <button type="button" className="notes-btn" onClick={() => setNotes("asked")}>
              <ScrollText size={17} />
              <span>Release notes</span>
            </button>
            <div className="status">
              <span className={`dot ${boot.runner ? (boot.runner.running ? "warn" : "ok") : "bad"}`} />
              {boot.targets.length > 1 ? (
                <select
                  value={boot.settings.runnerExe ?? ""}
                  aria-label="Runner whose mods Palm shows"
                  title="Palm shows and installs mods for this runner"
                  onChange={(e) => void store.useRunner(e.target.value)}
                >
                  {boot.targets.map((t) => (
                    <option key={t.exe} value={t.exe} disabled={!!t.error}>
                      {t.current && boot.runner?.running ? `${t.name} is running` : `${t.name}${t.current && boot.runner?.version ? ` ${boot.runner.version}` : ""}`}
                    </option>
                  ))}
                </select>
              ) : boot.runner ? (
                boot.runner.running ? `${boot.runner.name} is running` : `${boot.runner.name} ${boot.runner.version ?? "ready"}`
              ) : (
                "Vodka not set up"
              )}
            </div>
          </nav>
          <main ref={main} key={mod ?? page}>
            {mod ? (
              <Details uid={mod} onBack={() => setTrail((t) => t.slice(0, -1))} />
            ) : page === "home" ? (
              <Home />
            ) : page === "discover" ? (
              <Discover />
            ) : page === "installed" ? (
              <InstalledPage />
            ) : page === "downloads" ? (
              <Downloads />
            ) : page === "runners" ? (
              <Runners />
            ) : (
              <SettingsPage />
            )}
          </main>
        </div>
      )}
      {ask && <AskDialog key={ask.review?.token ?? ask.uid} ask={ask} />}
      {finding && <Finder onClose={() => setFinding(false)} />}
      {legal && store && (
        <Legal
          onClose={(hide) => {
            setLegal(false);
            if (hide) void api.saveSettings({ ...boot!.settings, startupNotice: false }).then(setBoot, () => {});
          }}
        />
      )}
      {notes && !legal && store && (
        <Notes
          onClose={() => {
            // Shown by itself after an update: closing it means it was read.
            if (notes === "update") void api.notesSeen();
            setNotes(null);
          }}
        />
      )}
      {dragging && (
        <div className="drop" role="status">
          <Download size={40} />
          <b>Drop to install</b>
          <small>Palm checks the file first.</small>
        </div>
      )}
      {updating && (
        <div className="updating" role="status">
          <img src={logo} alt="" width={84} height={84} />
          <b>Updating Palm to {palmUpdate}</b>
          <small>It restarts by itself.</small>
        </div>
      )}
      <div className="toasts" role="status" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={`${t.bad ? "bad" : ""} ${t.leaving ? "leaving" : ""}`}>
            {t.bad ? <TriangleAlert size={17} /> : <Check size={17} />}
            <span>{t.text}</span>
            <button type="button" className="icon" aria-label="Dismiss" onClick={() => dismiss(t.id)}>
              <X size={14} />
            </button>
          </div>
        ))}
      </div>
    </Ctx.Provider>
  );
}
