import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Boxes, Check, CircleHelp, Compass, Cpu, Download, House, Inbox as Tray, Keyboard, Lightbulb, ScrollText, Layers, Minus, Play, Search, Settings as Gear, Square, TriangleAlert, X } from "lucide-react";
import { api, MOD_FILES, pickLauncher, unread, versionText, type Boot, type Catalogue, type Chat, type Draft, type Installed, type Item, type Mail, type Stars, type Updates, type Word, VICEHOOK, VISE } from "./api";
import { again, useInstaller, type Failed } from "./install";
import { usePacks } from "./packs";
import { en, resolve, setLang, t, tn, tr } from "./i18n";
import { loadModTexts } from "./modtext";
import { stayCounted } from "./open";
import { play, press, setSounds } from "./sound";
import { Splash, type Stage } from "./Splash";
import { Button, Ctx, inUse, Modal, playLabel, shownList, type Page, type Store } from "./ui";
import logo from "./logo.svg";
import { Home } from "./pages/Home";
import { Discover } from "./pages/Discover";
import { Details } from "./pages/Details";
import { Library } from "./pages/Library";
import { Modpacks } from "./pages/Modpacks";
import { Downloads } from "./pages/Downloads";
import { SettingsPage } from "./pages/Settings";
import { Setup } from "./pages/Setup";
import { AskDialog } from "./pages/Ask";
import { Faq } from "./pages/Faq";
import { KeysPage } from "./pages/Keys";
import { DeckKeeper } from "./pages/StreamDeck";
import { Finder } from "./pages/Finder";
import { Notes } from "./pages/Notes";
import { VodkaWarning } from "./pages/Vodka";
import { WarningsNote } from "./pages/Warnings";
import { CrashReports } from "./pages/CrashReports";
import { Legal } from "./pages/Legal";
import { Runners } from "./pages/Runners";
import { AskAi, type AiCase } from "./pages/AskAi";
import { crashDraft, Report } from "./pages/Report";
import { Suggest } from "./pages/Suggest";
import { Inbox, InboxGuide } from "./pages/Inbox";
import { note, reported, setReported } from "./problems";

// The look chosen last time, so the start screen has it before the settings are read.
const LOOK = "palm.look";
try {
  Object.assign(document.documentElement.dataset, JSON.parse(localStorage.getItem(LOOK) ?? "{}"));
} catch {
  // Only a colour is lost.
}

/** A button on a toast. */
/** Set once the guide to the inbox was seen, or is not needed. */
const GUIDE = "palm.inbox.guide";
const UPDATE_STOPPED = en("The update of Palm did not go through. Windows or a security program may have blocked the installer. Look in its history, then try again, or download the installer and run it yourself.");
type Action = { label: string; run: () => void };

const NAV: [Page, string, typeof House][] = [
  ["home", en("Home"), House],
  ["discover", en("Discover"), Compass],
  ["modpacks", en("Modpacks"), Boxes],
  ["downloads", en("Downloads"), Download],
  ["runners", en("Runners"), Cpu],
  ["settings", en("Settings"), Gear],
];
/** What Ctrl and a number open. Modpacks came later and took no number, so the others keep theirs. */
const NUMBERED = NAV.filter(([id]) => id !== "modpacks");
/** The icon rail: Settings sits at the bottom instead. */
const RAIL: [Page, string, typeof House][] = [
  ["home", en("Home"), House],
  ["discover", en("Discover"), Compass],
  ["modpacks", en("Modpacks"), Boxes],
  ["installed", en("Your mods"), Layers],
  ["downloads", en("Downloads"), Download],
  ["runners", en("Runners"), Cpu],
];

function Titlebar({ active }: { active: number }) {
  const w = getCurrentWindow();
  return (
    <div className="titlebar" data-tauri-drag-region>
      <span data-tauri-drag-region>
        Palm
        {active > 0 && (
          <small data-tauri-drag-region title={t("People who have Palm open right now")}>
            {tn(active, "1 active now", "{n} active now")}
          </small>
        )}
      </span>
      <button type="button" aria-label={t("Minimise")} onClick={() => void w.minimize()}>
        <Minus size={15} />
      </button>
      <button type="button" aria-label={t("Maximise or restore")} onClick={() => void w.toggleMaximize()}>
        <Square size={12} />
      </button>
      <button type="button" className="close" aria-label={t("Close")} onClick={() => void w.close()}>
        <X size={16} />
      </button>
    </div>
  );
}

/** Says what the number on a menu button counts. */
const waits = (id: Page, n: number) => (id === "installed" ? tn(n, "1 update waiting", "{n} updates waiting") : t("{n} waiting", { n }));

/** Palm checks the mods of every runner. Only those of the one in use can be seen and updated, and nobody needs an update for a mod that is off. */
const here = (id: string, installed: Installed[]) => id.startsWith("foundation:") || installed.some((i) => i.record.id === id && i.state !== "off");

export function App() {
  const [boot, setBoot] = useState<Boot | null>(null);
  const [fatal, setFatal] = useState("");
  const [stage, setStage] = useState<Stage>("setup");
  const [catalogue, setCatalogue] = useState<Catalogue | null>(null);
  // Read when a toast's button is pressed, long after the toast was made.
  const catalogueRef = useRef(catalogue);
  catalogueRef.current = catalogue;
  const [loading, setLoading] = useState(false);
  const [open, setOpen] = useState(0);
  const [stars, setStars] = useState<Stars>({ stars: {}, mine: [] });
  const [installed, setInstalled] = useState<Installed[]>([]);
  const [updates, setUpdates] = useState<Updates | null>(null);
  const [items, setItems] = useState<Item[]>([]);
  const [page, setPage] = useState<Page>("home");
  // The mods opened one from another, so Back goes to the one before.
  const [trail, setTrail] = useState<string[]>([]);
  const mod = trail.at(-1) ?? null;
  // For each opened mod, the list it was opened from, so the arrows step through that list.
  const near = useRef<(string[] | null)[]>([]);
  const [views, setViews] = useState<Store["views"]>({});
  const [finding, setFinding] = useState(false);
  // The icon rail with its names beside the icons; the logo switches it.
  const [wide, setWide] = useState(localStorage.getItem("palm.rail") === "wide");
  const [dragging, setDragging] = useState(false);
  const [starting, setStarting] = useState(false);
  const [tick, setTick] = useState(0);
  const [toasts, setToasts] = useState<{ id: number; text: string; bad?: boolean; leaving?: boolean; action?: Action; report?: Partial<Draft> }[]>([]);
  const [reporting, setReporting] = useState<Partial<Draft> | null>(null);
  const [suggesting, setSuggesting] = useState(false);
  const [mail, setMail] = useState<Mail | null>(null);
  const [inbox, setInbox] = useState(false);
  const told = useRef(0);
  // The guide to the inbox: wanted until it was seen, then `done`, or `opened` while the inbox it led to is open.
  const [guide, setGuide] = useState<"wanted" | "opened" | "done">("done");
  const version = boot?.version ?? "";
  const versionRef = useRef(version);
  versionRef.current = version;
  const [palmUpdate, setPalmUpdate] = useState<string | null>(null);
  /** This Palm is too old to be used: it can update itself, or has to be downloaded. */
  const [tooOld, setTooOld] = useState<"" | "update" | "download">("");
  /** Why the last update of Palm failed. */
  const [stuck, setStuck] = useState("");
  const [notes, setNotes] = useState<"update" | "asked" | null>(null);
  const [legal, setLegal] = useState(false);
  const [vodka, setVodka] = useState(false);
  const [word, setWord] = useState(false);
  const [updating, setUpdating] = useState(false);
  const main = useRef<HTMLElement>(null);
  // How far each screen was scrolled when a mod was opened from it, so Back lands on the same spot.
  const scrolled = useRef<Record<string, number>>({});
  // The pages left through the menu, each with the mods open on it, for the mouse's Back button.
  const past = useRef<{ page: Page; trail: string[]; near: (string[] | null)[]; scrolled: Record<string, number> }[]>([]);

  const dismiss = (id: number) => {
    setToasts((t) => t.map((x) => (x.id === id ? { ...x, leaving: true } : x)));
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), 220);
  };
  const toast = useCallback((text: string, bad?: boolean, action?: Action, report?: Partial<Draft>) => {
    if (bad) note(text);
    // One report of the same error is enough.
    if (report?.error && reported(versionRef.current, report.error)) report = undefined;
    const id = Date.now() + Math.random();
    // Installing again brings the window where the user can allow the file.
    if (bad && /Windows[ -]S(ecurity|icherheit)/.test(text)) action = { label: t("Open Protection history"), run: () => void api.openProtectionHistory().catch(() => {}) };
    // Signed in, GitHub answers 5,000 questions an hour instead of 60.
    if (bad && /(Signing in to|Anmeldung bei) GitHub/.test(text))
      action = {
        label: t("Sign in to GitHub"),
        run: () => {
          near.current = [];
          setTrail([]);
          setViews((all) => ({ ...all, settings: "sources" }));
          setPage("settings");
        },
      };
    setToasts((all) => [...all.slice(-2), { id, text, bad, action, report }]);
    if (!action) setTimeout(() => dismiss(id), bad ? 9000 : 4000);
  }, []);

  const attempt = useCallback<Store["attempt"]>(
    async (f, done) => {
      try {
        await f();
        if (done) toast(done);
        return true;
      } catch (e) {
        const why = String(e);
        // Most messages say what to do. One from Windows, from a damaged file or from Palm's own code does not.
        const odd = /\(os error \d+\)|at line \d+ column \d+|^\w*Error:/.test(why);
        toast(why, true, undefined, odd ? { error: why } : undefined);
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

  useEffect(() => {
    void api.starsMine().then((own) => setStars((x) => ({ ...x, mine: own.mine })), () => {});
    // Without an answer the mods simply show no stars.
    void api.stars().then(setStars, () => {});
  }, []);
  useEffect(() => stayCounted(setOpen), []);
  // The game has just ended. If it crashed, Home says what may be the cause; elsewhere a message leads there.
  const pageRef = useRef(page);
  pageRef.current = page;
  const crashTold = useRef(0);
  useEffect(() => {
    const off = listen("played", async () => {
      const [c, h] = await Promise.all([api.lastCrash(), api.hunt()]).catch(() => [null, null] as const);
      // An older one was there before this session.
      if (!c || h || c.at === crashTold.current || Date.now() / 1000 - c.at > 120) return;
      crashTold.current = c.at;
      await reload();
      if (pageRef.current !== "home") toast(t("The game crashed"), true, { label: t("Show"), run: () => goTo.current("home") });
    });
    return () => void off.then((f) => f());
  }, [reload, toast]);
  const star = useCallback(
    async (target: string, on: boolean) => {
      await attempt(async () => {
        const n = await api.star(target, on);
        setStars((x) => ({ stars: { ...x.stars, [target]: n }, mine: on ? [...x.mine.filter((m) => m !== target), target] : x.mine.filter((m) => m !== target) }));
      });
    },
    [attempt],
  );

  const refreshCatalogue = useCallback(
    async (fresh: boolean) => {
      setLoading(true);
      // The list from last time fills the pages while the sources are asked.
      if (!catalogueRef.current) await api.catalogueKept().then((c) => c && setCatalogue(c), () => {});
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
    async (name: string, added: string[]) => {
      toast(t("{name} is installed", { name }));
      if (added.length) toast(t("{name} brought new parts: {list}. To leave them out, open the mod in Your mods and press Choose parts under Advanced.", { name, list: added.join(", ") }), true);
      await reload();
    },
    [toast, reload],
  );
  const [ai, setAi] = useState<AiCase | null>(null);
  // A failed install offers a ready request for an AI assistant, so its toast stays until dismissed.
  const goTo = useRef<Store["go"]>(() => {});
  const openMod = useRef<Store["openMod"]>(() => {});
  const fail = useCallback(
    (text: string, f: Failed) => {
      toast(text, true, {
        label: t("Ask an AI"),
        run: () => {
          const m = catalogueRef.current?.mods.find((x) => x.uid === f.uid);
          setAi({ tried: t("I tried to install {name} with Palm.", { name: f.name }), mod: { name: f.name, version: f.tag ?? m?.version, source: m?.source, page: m?.page }, error: f.error });
        },
      }, { category: "install", title: t("{name} could not be installed", { name: f.name }), error: f.error });
    },
    [toast, refreshCatalogue],
  );
  const wantLoaders = useRef(false);
  const kept = useCallback(
    (name: string, program?: string) =>
      program
        ? toast(t("{name} is a program, so it only works once you start it. Palm never does that. Start it only if you trust its author.", { name }), true, { label: t("Show program"), run: () => void attempt(() => api.reveal(program)) })
        : toast(t("{name} is in your download folder. It is a program: Palm never starts it, and it can harm your PC.", { name }), true),
    [attempt, toast],
  );
  const { jobs, ask, install, onDownloads } = useInstaller(installedNow, fail, useCallback(() => wantLoaders.current, []), useCallback((uid: string) => doubted.current(uid), []), kept, reload);
  const doubted = useRef<(uid: string) => Word | null>(() => null);
  const packs = usePacks(install, toast, reload, boot?.runner?.dir, (uid) => !!catalogueRef.current?.mods.some((m) => m.uid === uid));
  inUse.runner = boot?.runner?.name ?? "";
  inUse.vodka = !!boot?.targets.some((x) => /^Vodka(?! Continued)/.test(x.name));
  // Asked before an install. Loaders are left out: Palm checks itself whether they fit the runner. So is a mod that is
  // there already, and a folder of the user's own, which is no runner anyone could report on.
  doubted.current = (uid) => {
    const r = boot?.runner;
    if (!r || r.custom || uid === VISE || uid === VICEHOOK || installed.some((i) => i.record.info.uid === uid)) return null;
    const word = catalogue?.mods.find((m) => m.uid === uid)?.runners.find((w) => w.runner === r.name);
    if (word) return word.status === "yes" ? null : word;
    return { runner: r.name, status: "unknown", kind: "none", yes: 0, total: 0, text: "", quote: null };
  };

  // Something failed in Palm itself, here or in its core. The report is offered once, and only opened by the user.
  useEffect(() => {
    const offered = new Set<string>();
    const offer = (start: Partial<Draft>) => {
      const error = start.error ?? "";
      if (offered.has(error) || reported(versionRef.current, error)) return;
      offered.add(error);
      toast(t("Something went wrong in Palm."), true, undefined, start);
    };
    const here = (e: Event) => offer((e as CustomEvent<Partial<Draft>>).detail);
    window.addEventListener("palm-trouble", here);
    const off = listen<string>("trouble", (e) => offer({ category: "crash", error: e.payload }));
    return () => {
      window.removeEventListener("palm-trouble", here);
      void off.then((f) => f());
    };
  }, [toast]);

  const openInbox = useCallback((from: "opened" | "done" = "done") => {
    localStorage.setItem(GUIDE, "1");
    setGuide(from);
    setInbox(true);
  }, []);
  // Answers to the user's reports: looked for at the start, after sending one, and now and then.
  const readMail = useCallback(
    () =>
      void api.reportMail().then((m) => {
        // Without a connection the answers already here stay.
        setMail((old) => (m.error && old ? { ...m, chats: old.chats } : m));
        if (m.error) return;
        // Messages are numbered through, so a higher number is one not told yet.
        const n = Math.max(0, ...m.chats.flatMap((c) => c.messages.filter((x) => x.dev && !x.seen).map((x) => x.n)));
        if (n > told.current) toast(t("Palm's developer answered you."), false, { label: t("Open inbox"), run: () => openInbox() });
        told.current = Math.max(told.current, n);
      }, () => {}),
    [toast, openInbox],
  );
  const onMail = useCallback((chat: Chat) => setMail((m) => m && { ...m, chats: m.chats.map((c) => (c.key === chat.key ? chat : c)) }), []);
  // Decided once, at the first start with an inbox. Whoever sends something later reads about it right then.
  const looked = !!mail;
  const anySent = !!mail?.sent.length;
  useEffect(() => {
    if (!looked || localStorage.getItem(GUIDE)) return;
    if (anySent) setGuide("wanted");
    else localStorage.setItem(GUIDE, "1");
  }, [looked]);
  const started = !!boot;
  useEffect(() => {
    if (!started || reporting || suggesting) return;
    readMail();
    const timer = setInterval(readMail, 10 * 60_000);
    return () => clearInterval(timer);
  }, [started, !!reporting, suggesting, readMail]);

  // Before the press does its work: a switch still shows what it was.
  useEffect(() => {
    document.addEventListener("click", press, true);
    return () => document.removeEventListener("click", press, true);
  }, []);

  useEffect(() => {
    api
      .boot()
      .then(async (b) => {
        // Before the first screen, so it never claims that nothing is installed.
        setStage("mods");
        await api.installed().then(setInstalled, (e) => toast(t("Your mods could not be loaded: {why}", { why: tr(String(e)) }), true));
        setBoot(b);
        setStage("ready");
        void api.reportState().then(({ crash }) => {
          if (!crash || reported(b.version, crash)) return;
          // The user agreed to that. If it cannot be sent now, it waits like any other report.
          if (b.settings.crashReports)
            void api
              .reportMake({ ...crashDraft("Palm crashed"), error: crash }, [])
              .then(api.reportSend)
              .then(() => setReported(b.version, crash), () => {});
          else toast(t("Palm ran into an error last time."), true, undefined, { category: "crash", error: crash });
        }, () => {});
        if (b.settings.startupNotice) setLegal(true);
        if (b.showNotes) setNotes("update");
        setVodka(b.showVodka);
        setWord(b.showWarnings);
        if (b.settings.startPage === "installed" || NAV.some(([id]) => id === b.settings.startPage)) setPage(b.settings.startPage as Page);
        void refreshCatalogue(false).then(() => {
          if (b.settings.refreshOnStart && b.settings.onboarded) void api.checkUpdates(false).then(setUpdates, () => {});
        });
      })
      .catch((e) => setFatal(String(e)));
    void api.downloads().then(setItems);
    const off = listen<Item[]>("downloads", (e) => {
      setItems(e.payload);
      onDownloads(e.payload);
    });
    return () => void off.then((f) => f());
  }, [refreshCatalogue, onDownloads, toast]);

  const updatePalm = useCallback(async () => {
    setUpdating(true);
    setStuck("");
    // On success the installer closes Palm, so coming back here means it did not work.
    await attempt(() =>
      api.installAppUpdate().catch((e) => {
        setStuck(String(e));
        // This one gets a window of its own.
        if (String(e) !== UPDATE_STOPPED) throw e;
      }),
    );
    setUpdating(false);
  }, [attempt]);
  // At start a new version installs right away. One found later waits for a click.
  const auto = boot?.settings.autoUpdate;
  const palmAsked = useRef(false);
  useEffect(() => {
    if (auto === undefined) return;
    const check = (first: boolean) => {
      // Only the check at the start locks, also when it had no connection: a later one would take away what is being worked on.
      const start = !palmAsked.current;
      palmAsked.current = true;
      return api.appUpdate().then(
        (v) => {
          if (v?.must && start) setTooOld(v.installed ? "update" : "download");
          if (!auto && !v?.must) return;
          setPalmUpdate(v?.version ?? null);
          if (!v?.installed || !first) return;
          // Trying by itself again would only close Palm at every start.
          if (v.failed) setStuck(UPDATE_STOPPED);
          else if (auto) void updatePalm();
        },
        () => {}, // offline, or a copy that was not installed
      );
    };
    void check(performance.now() < 20_000);
    const t = setInterval(() => void check(false), 4 * 3600_000);
    return () => clearInterval(t);
  }, [auto, updatePalm]);

  // Palm may stay open for days, so mods are looked at again when it comes to the front, at most once an hour.
  const refresh = boot?.settings.refreshOnStart && boot.settings.onboarded;
  const askedAt = useRef(Date.now());
  useEffect(() => {
    if (!refresh) return;
    const again = () => {
      if (Date.now() - askedAt.current < 3600_000) return;
      askedAt.current = Date.now();
      void api.checkUpdates(false).then(setUpdates, () => {});
    };
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [refresh]);

  // A link on a website asks for a mod's page. Shown once the list is there, and not over a first start.
  const [wanted, setWanted] = useState<string | null>(null);
  useEffect(() => {
    void api.wanted().then((uid) => uid && setWanted(uid));
    const off = listen<string>("wanted", (e) => setWanted(e.payload));
    return () => void off.then((f) => f());
  }, []);
  const settled = !!boot?.settings.onboarded && !!catalogue && !loading;
  const wantedHere = !!wanted && !!catalogue?.mods.some((m) => m.uid === wanted);
  useEffect(() => {
    if (!wanted || !boot?.settings.onboarded || !(wantedHere || settled)) return;
    setWanted(null);
    if (wantedHere) goTo.current("discover"), openMod.current(wanted);
    else toast(t("The link asks for {mod}, but Palm does not list it. It may be on a source you have not turned on.", { mod: wanted.replace(/^\w+:/, "") }), true);
  }, [wanted, wantedHere, settled, boot?.settings.onboarded, toast]);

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
    localStorage.setItem(LOOK, JSON.stringify({ accent: boot.settings.accent, still: String(boot.settings.reduceMotion) }));
  }, [boot]);

  useLayoutEffect(() => void main.current?.scrollTo(0, scrolled.current[mod ?? page] ?? 0), [page, mod]);

  const playGame = useCallback(async () => {
    if (!boot) return;
    const { launcher, settings } = boot;
    if (!launcher) {
      const p = await pickLauncher();
      if (p) await attempt(async () => setBoot(await api.saveSettings({ ...settings, launcherExe: p })), t("Launcher set"));
      return;
    }
    setStarting(true);
    play("start");
    const ok = await attempt(api.startGame, launcher.direct ? t("Starting the game") : t("Opening {name}. Press Play there.", { name: launcher.name }));
    // The launcher needs a moment before anything can be seen of it.
    setTimeout(() => {
      setStarting(false);
      void reload();
    }, ok ? 6000 : 0);
  }, [boot, attempt, reload]);

  // Another runner has its own VISE and ViceHook, so what was found for the last one no longer holds.
  const checked = useRef(false);
  checked.current = !!updates;
  const runnerDir = boot?.runner?.dir;
  useEffect(() => {
    if (runnerDir && checked.current) void api.checkUpdates(false).then(setUpdates, () => {});
  }, [runnerDir]);

  // An update found earlier no longer counts once the mod is at that version, however it got there.
  const live = useMemo(() => {
    if (!updates) return null;
    const bare = (v: string | null) => (v ?? "").replace(/^v/i, "");
    const left = Object.entries(updates.updates)
      // A loader that was there by hand has a record once Palm manages it: its update moves to that record.
      .map(([id, u]) => [installed.find((i) => `foundation:${i.record.framework}` === id)?.record.id ?? id, u] as const)
      .filter(([id]) => here(id, installed))
      .filter(([id, u]) => !installed.some((i) => i.record.id === id && bare(i.record.version) === bare(u.tag)));
    // A mod whose version the user keeps only shows its update as a hint, so nothing updates it in passing.
    const kept = (id: string) => installed.find((i) => i.record.id === id)?.record.keep;
    return { ...updates, updates: Object.fromEntries(left.filter(([id]) => !kept(id))), kept: Object.fromEntries(left.filter(([id]) => kept(id))) };
  }, [updates, installed]);

  const store = useMemo<Store | null>(
    () =>
      boot && {
        boot, setBoot, setPalmUpdate, catalogue, loading, refreshCatalogue, installed, updates: live, reload, tick, items, page, jobs, toast, attempt,
        askAi: setAi,
        report: (start) => setReporting(start ?? {}),
        suggest: () => setSuggesting(true),
        install: (t) => void install(t),
        packs,
        putBack: (list) =>
          void (async () => {
            // The loaders first: the others are checked against them.
            for (const m of [...list].sort((a, b) => Number(!!b.record.framework) - Number(!!a.record.framework))) {
              const t = again(m, items);
              if (t) await install(t);
            }
          })(),
        checkUpdates: async () => {
          await attempt(async () => {
            const u = await api.checkUpdates(true);
            askedAt.current = Date.now();
            setUpdates(u);
            const mine = Object.entries(u.updates).filter(([id]) => here(id, installed));
            const n = mine.filter(([, x]) => !x.kept).length;
            const kept = mine.length - n;
            toast(
              u.errors.length
                ? t("Could not check: {why}", { why: u.errors.map(tr).join("; ") })
                : n
                  ? tn(n, "1 update available", "{n} updates available")
                  : kept
                    ? tn(kept, "1 update for a mod whose version you keep", "{n} updates for mods whose version you keep")
                    : t("No updates found"),
              u.errors.length > 0,
            );
          });
        },
        views,
        setView: (p, v) => setViews((all) => ({ ...all, [p]: v })),
        go: (p, v) => {
          if (p !== page || mod) past.current = [...past.current.slice(-49), { page, trail, near: near.current, scrolled: { ...scrolled.current, [mod ?? page]: main.current?.scrollTop ?? 0 } }];
          scrolled.current = {}; // a page opened from the menu starts at the top
          near.current = [];
          setTrail([]);
          Object.assign(shownList, { from: 0, to: 24 });
          setPage(p);
          if (v) setViews((all) => ({ ...all, [p]: v }));
        },
        openMod: (uid) => {
          if (uid === mod) return;
          scrolled.current[mod ?? page] = main.current?.scrollTop ?? 0;
          delete scrolled.current[uid]; // and so does a mod
          near.current = [...near.current.slice(0, trail.length), !mod && shownList.uids.includes(uid) ? [...shownList.uids] : null];
          setTrail((t) => [...t, uid]);
        },
        stepMod: (uid) => {
          delete scrolled.current[uid];
          setTrail((t) => [...t.slice(0, -1), uid]);
        },
        playGame: () => void playGame(),
        useRunner: async (exe) => {
          if (await attempt(async () => setBoot(await api.saveSettings({ ...boot.settings, runnerExe: exe })))) await reload();
        },
        starting,
        stars,
        star,
      },
    [stars, star, views, playGame, starting, boot, catalogue, loading, refreshCatalogue, installed, live, reload, tick, items, page, mod, trail, jobs, install, packs.run, packs.start, toast, attempt],
  );
  if (store) {
    goTo.current = store.go;
    openMod.current = store.openMod;
  }

  /** One step back: out of a dialog, out of a mod, or to the page before. */
  const back = useRef(() => {});
  back.current = () => {
    const open = [...document.querySelectorAll("dialog[open]")].at(-1);
    if (open) return void open.dispatchEvent(new Event("cancel", { cancelable: true }));
    if (!boot?.settings.onboarded) return;
    if (trail.length) return setTrail(trail.slice(0, -1));
    if (page === "modpacks" && views.modpacks?.includes(":")) return setViews((all) => ({ ...all, modpacks: "explore" }));
    const to = past.current.pop();
    if (!to) return;
    scrolled.current = to.scrolled;
    near.current = to.near;
    setTrail(to.trail);
    setPage(to.page);
  };

  // Read through a ref, so the listeners below are set up once.
  const now = useRef(store);
  now.current = store;
  wantLoaders.current = !!boot?.settings.fetchLoaders;
  useEffect(() => {
    const ready = () => now.current?.boot.settings.onboarded && !document.querySelector("dialog[open]");
    const key = (e: KeyboardEvent) => {
      // A field that records a key has taken this one.
      if (e.defaultPrevented) return;
      if ((e.altKey && e.key === "ArrowLeft") || e.key === "BrowserBack") {
        e.preventDefault();
        return back.current();
      }
      if (!e.ctrlKey || e.altKey || e.shiftKey) return;
      const k = e.key.toLowerCase();
      const to = k === "i" ? (["installed"] as const) : NUMBERED[Number(k) - 1];
      if (k !== "k" && k !== "f" && !to) return;
      e.preventDefault();
      if (!ready()) return;
      const box = document.querySelector<HTMLInputElement>("main .search input");
      if (to) now.current!.go(to[0]);
      else if (k === "f" && box) box.select();
      else setFinding(true);
    };
    // The Back button on the side of a mouse.
    const side = (e: MouseEvent) => {
      if (e.button !== 3) return;
      e.preventDefault();
      back.current();
    };
    document.addEventListener("keydown", key);
    document.addEventListener("mouseup", side);
    const off = getCurrentWindow().onDragDropEvent(({ payload: p }) => {
      if (p.type === "over") return;
      setDragging(p.type === "enter" && !!ready());
      const s = now.current;
      if (p.type !== "drop" || !s || !ready()) return;
      const name = (f: string) => f.replace(/^.*[\\/]/, "");
      const good = p.paths.filter((f) => MOD_FILES.includes(f.split(".").at(-1)!.toLowerCase()));
      if (!good.length) return s.toast(t("Drop a mod file: {types}", { types: MOD_FILES.join(", ") }), true);
      if (!s.boot.runner) {
        s.toast(t("Set up a runner first, so Palm knows where to install mods."), true);
        return s.go("settings", "folders");
      }
      s.go("installed", "all");
      good.forEach((f) => s.install({ key: f, name: name(f), from: { file: f } }));
    });
    return () => {
      document.removeEventListener("keydown", key);
      document.removeEventListener("mouseup", side);
      void off.then((f) => f());
    };
  }, []);

  const spoken = resolve(boot?.settings.language);
  setLang(spoken);
  const [, textsCame] = useState(false);
  useEffect(() => {
    if (spoken === "zh") void loadModTexts().then(() => textsCame(true), () => {});
  }, [spoken]);
  if (fatal)
    return (
      <>
        <Titlebar active={open} />
        <div className="fatal" role="alert">
          <img src={logo} alt="" width={64} height={64} />
          <p>{t("Palm could not start: {why}", { why: tr(fatal) })}</p>
          <p className="soft">{t("Your mods are not affected.")}</p>
          <Button kind="main" onClick={() => location.reload()}>
            {t("Try again")}
          </Button>
          <Button onClick={() => setReporting({ category: "crash", error: fatal })}>{t("Report this problem")}</Button>
        </div>
        {reporting && <Report start={reporting} repo="" version="" onClose={() => setReporting(null)} />}
      </>
    );
  if (!store || !boot)
    return (
      <>
        <Splash stage={stage} />
        <Titlebar active={open} />
      </>
    );

  if (tooOld)
    return (
      <>
        <Titlebar active={open} />
        <div className="fatal" role="alert">
          <img src={logo} alt="" width={64} height={64} />
          <h1>{updating ? t("Updating Palm to {version}", { version: palmUpdate ?? "" }) : t("This Palm is too old")}</h1>
          <p>{updating ? t("It restarts by itself.") : t("You have {have}. Update to {version} to go on using Palm.", { have: versionText(boot), version: palmUpdate ?? "" })}</p>
          <p className="soft">{t("Your mods are not affected.")}</p>
          {stuck && <p>{tr(stuck)}</p>}
          {!updating && tooOld === "update" && (
            <Button kind="main" onClick={() => void updatePalm()}>
              {stuck ? t("Try again") : t("Update Palm")}
            </Button>
          )}
          {!updating && (tooOld === "download" || stuck) && <Button onClick={() => void api.openUrl(`${boot.repo}/releases/latest`)}>{t("Download the installer")}</Button>}
        </div>
      </>
    );

  const active = items.filter((i) => i.state === "active" || i.state === "queued").length;
  /** Something is in front of the window, so nothing else is asked now. */
  const covered = vodka || word || legal || !!notes || inbox || suggesting || !!reporting || finding || !!ask || !!ai || updating || stuck === UPDATE_STOPPED;
  const answers = mail?.chats.reduce((all, c) => all + unread(c), 0) ?? 0;
  const count: Partial<Record<Page, number>> = { downloads: active,
    // Every update that waits: mods, mods kept at their version, and VISE or ViceHook put there by hand.
    installed: Object.keys(live?.updates ?? {}).length + Object.keys(live?.kept ?? {}).length,
  };

  // The runner Palm manages, and the way to another one.
  const status = (
    <div className="status" title={boot.runner ? `${tr(boot.runner.name)} ${boot.runner.version ?? ""}` : t("No runner set up")}>
      <span className={`dot ${boot.runner ? (boot.runner.running ? "warn" : "ok") : "bad"}`} />
      {boot.targets.length > 1 ? (
        <select
          value={boot.settings.runnerExe ?? ""}
          aria-label={t("Runner whose mods Palm shows")}
          title={t("Palm shows and installs mods for this runner")}
          onChange={(e) => void store.useRunner(e.target.value)}
        >
          {boot.targets.map((x) => (
            <option key={x.exe} value={x.exe} disabled={!!x.error}>
              {x.current && boot.runner?.running ? t("{name} is running", { name: tr(x.name) }) : `${tr(x.name)}${x.current && boot.runner?.version ? ` ${boot.runner.version}` : ""}`}
            </option>
          ))}
        </select>
      ) : (
        <span>{!boot.runner ? t("No runner set up") : boot.runner.running ? t("{name} is running", { name: tr(boot.runner.name) }) : `${tr(boot.runner.name)} ${boot.runner.version ?? t("ready")}`}</span>
      )}
    </div>
  );

  return (
    <>
    <Splash stage={stage} />
    <Ctx.Provider value={store}>
      <DeckKeeper />
      <Titlebar active={open} />
      {!boot.settings.onboarded ? (
        <Setup />
      ) : (
        <div className="shell" data-page={mod ? "details" : page} data-rail={wide ? "wide" : undefined}>
          <nav className={wide ? "rail wide" : "rail"} aria-label={t("Main")}>
            <button
              type="button"
              className="rail-logo"
              aria-expanded={wide}
              aria-label={wide ? t("Hide the names") : t("Show the names")}
              title={wide ? t("Hide the names") : t("Show the names")}
              onClick={() => {
                localStorage.setItem("palm.rail", wide ? "" : "wide");
                setWide(!wide);
              }}
            >
              <img src={logo} alt="" width={34} height={34} />
              {wide && <b>Palm</b>}
            </button>
            {RAIL.map(([id, name, Icon]) => {
              const n = count[id];
              return (
                <button key={id} type="button" data-tour={id === "modpacks" ? "tab" : undefined} aria-label={t(name)} title={n ? `${t(name)}: ${waits(id, n)}` : t(name)} aria-current={page === id && !mod ? "page" : undefined} onClick={() => {
                    if (page !== id || mod) play("nav");
                    store.go(id);
                  }}>
                  <Icon size={21} />
                  {wide && <span>{t(name)}</span>}
                  {!!n && <i aria-label={waits(id, n)}>{n}</i>}
                </button>
              );
            })}
            <button type="button" aria-label={t("Key bindings")} title={t("Key bindings")} aria-current={page === "keys" && !mod ? "page" : undefined} onClick={() => {
                if (page !== "keys" || mod) play("nav");
                store.go("keys");
              }}>
              <Keyboard size={21} />
              {wide && <span>{t("Key bindings")}</span>}
            </button>
            <button type="button" aria-label={t("Search")} title={`${t("Search")} (${t("Ctrl K")})`} onClick={() => setFinding(true)}>
              <Search size={21} />
              {wide && <span>{t("Search")}</span>}
            </button>
            <div className="push" />
            {palmUpdate && !updating && (
              <button type="button" className="fresh" title={t("Update to {version}", { version: palmUpdate })} aria-label={t("Update to {version}", { version: palmUpdate })} onClick={() => void updatePalm()}>
                <Download size={21} />
                {wide && <span>{t("Update to {version}", { version: palmUpdate })}</span>}
              </button>
            )}
            {boot.runner && !boot.runner.custom && (
              <button type="button" className="rail-play" title={playLabel(boot)} aria-label={playLabel(boot)} disabled={starting || boot.runner.running} onClick={store.playGame}>
                <Play size={19} fill="currentColor" />
                {wide && <span>{playLabel(boot)}</span>}
              </button>
            )}
            {!!mail?.sent.length && (
              <button type="button" aria-label={t("Inbox")} title={answers ? `${t("Inbox")}: ${tn(answers, "1 new answer", "{n} new answers")}` : t("Inbox")} data-inbox onClick={() => openInbox()}>
                <Tray size={21} />
                {wide && <span>{t("Inbox")}</span>}
                {!!answers && <i aria-label={tn(answers, "1 new answer", "{n} new answers")}>{answers}</i>}
              </button>
            )}
            <button type="button" aria-label={t("Suggest a feature")} title={t("Suggest a feature")} onClick={store.suggest}>
              <Lightbulb size={21} />
              {wide && <span>{t("Suggest a feature")}</span>}
            </button>
            <button type="button" aria-label={t("FAQ")} title={`${t("FAQ")}: ${t("Help and answers to common questions")}`} aria-current={page === "help" && !mod ? "page" : undefined} onClick={() => {
                if (page !== "help" || mod) play("nav");
                store.go("help");
              }}>
              <CircleHelp size={21} />
              {wide && <span>{t("FAQ")}</span>}
            </button>
            <button type="button" aria-label={t("Release notes")} title={t("Release notes")} onClick={() => setNotes("asked")}>
              <ScrollText size={21} />
              {wide && <span>{t("Release notes")}</span>}
            </button>
            <button type="button" aria-label={t("Settings")} title={t("Settings")} aria-current={page === "settings" && !mod ? "page" : undefined} onClick={() => {
                if (page !== "settings" || mod) play("nav");
                store.go("settings");
              }}>
              <Gear size={21} />
              {wide && <span>{t("Settings")}</span>}
            </button>
            {status}
            {wide && <small className="ver">Palm {versionText(boot)}</small>}
          </nav>
          <main ref={main} key={mod ?? page}>
            {mod ? (
              <Details uid={mod} near={near.current[trail.length - 1] ?? null} onBack={() => setTrail((t) => t.slice(0, -1))} />
            ) : page === "home" ? (
              <Home />
            ) : page === "discover" ? (
              <Discover />
            ) : page === "modpacks" ? (
              <Modpacks />
            ) : page === "installed" ? (
              <Library />
            ) : page === "downloads" ? (
              <Downloads />
            ) : page === "runners" ? (
              <Runners />
            ) : page === "keys" ? (
              <KeysPage />
            ) : page === "help" ? (
              <Faq />
            ) : (
              <SettingsPage />
            )}
          </main>
        </div>
      )}
      {ask && <AskDialog key={ask.review?.token ?? ask.uid} ask={ask} />}
      {ai && <AskAi c={ai} onClose={() => setAi(null)} />}
      {guide === "wanted" && anySent && boot.settings.onboarded && boot.settings.crashReports !== null && !covered && (
        <InboxGuide
          onOpen={() => openInbox("opened")}
          onClose={() => {
            localStorage.setItem(GUIDE, "1");
            setGuide("done");
          }}
        />
      )}
      {inbox && mail && <Inbox mail={mail} guide={guide === "opened"} onMail={onMail} reload={readMail} onClose={() => (setInbox(false), setGuide("done"))} />}
      {suggesting && <Suggest onClose={() => setSuggesting(false)} />}
      {reporting && <Report start={reporting} repo={boot.repo} version={boot.version} onClose={() => setReporting(null)} />}
      {finding && <Finder onClose={() => setFinding(false)} />}
      {vodka && store && (
        <VodkaWarning
          onClose={() => {
            setVodka(false);
            void store.attempt(() => api.vodkaSeen());
          }}
        />
      )}
      {word && !vodka && store && (
        <WarningsNote
          onClose={() => {
            setWord(false);
            void store.attempt(() => api.warningsSeen());
          }}
        />
      )}
      {legal && !vodka && !word && store && (
        <Legal
          onClose={(hide) => {
            setLegal(false);
            if (hide) void api.saveSettings({ ...boot!.settings, startupNotice: false }).then(setBoot, () => {});
          }}
        />
      )}
      {notes && !legal && !vodka && !word && store && (
        <Notes
          onClose={() => {
            // Shown by itself after an update: closing it means it was read.
            if (notes === "update") void api.notesSeen();
            setNotes(null);
          }}
        />
      )}
      {boot?.settings.crashReports === null && boot.settings.onboarded && !covered && <CrashReports onAnswer={(crashReports) => void store?.attempt(async () => setBoot(await api.saveSettings({ ...boot.settings, crashReports })))} />}
      {stuck === UPDATE_STOPPED && !updating && !notes && !legal && !vodka && !word && (
        <Modal
          title={t("Palm was not updated")}
          onClose={() => setStuck("")}
          foot={
            <>
              <Button onClick={() => void api.openUrl(`${boot.repo}/releases/latest`)}>{t("Download the installer")}</Button>
              <Button kind="main" onClick={() => void updatePalm()}>
                {t("Try again")}
              </Button>
            </>
          }
        >
          <p>{t(UPDATE_STOPPED)}</p>
        </Modal>
      )}
      {dragging && (
        <div className="drop" role="status">
          <Download size={40} />
          <b>{t("Drop to install")}</b>
          <small>{t("Palm checks the file first.")}</small>
        </div>
      )}
      {updating && (
        <div className="updating" role="status">
          <img src={logo} alt="" width={84} height={84} />
          <b>{t("Updating Palm to {version}", { version: palmUpdate ?? "" })}</b>
          <small>{t("It restarts by itself.")}</small>
        </div>
      )}
      <div className="toasts" role="status" aria-live="polite">
        {toasts.map((x) => (
          <div key={x.id} className={`${x.bad ? "bad" : ""} ${x.leaving ? "leaving" : ""}`}>
            {x.bad ? <TriangleAlert size={17} /> : <Check size={17} />}
            <span>{tr(x.text)}</span>
            {x.action && (
              <Button
                kind="quiet"
                onClick={() => {
                  x.action!.run();
                  dismiss(x.id);
                }}
              >
                {x.action.label}
              </Button>
            )}
            {x.report && (
              <Button
                kind="quiet"
                onClick={() => {
                  setReporting(x.report!);
                  dismiss(x.id);
                }}
              >
                {t("Report this problem")}
              </Button>
            )}
            <button type="button" className="icon" aria-label={t("Dismiss")} onClick={() => dismiss(x.id)}>
              <X size={14} />
            </button>
          </div>
        ))}
      </div>
    </Ctx.Provider>
    </>
  );
}
