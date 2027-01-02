// Types and calls that mirror src-tauri/src/app.rs.
import type { Cap } from "./keyboard";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { en, locale, t } from "./i18n";

export type Works = { build: string; name: string; yes: number; n: number; dev: boolean };
/** A download Windows Security blocked. `sha256` is the download's own; `published`: it is the one its source names. */
export type Blocked = { file: string; /** The flagged files inside it. */ inner: string[]; threat: string | null; version: string | null; from: string; sha256: string | null; published: boolean; /** How much the name of the threat says. */ grade: "unwanted" | "guess" | "unnamed" | "confirmed" };
/** Does a mod work on one runner: confirmed, confirmed not, or nobody knows. */
export type Word = { runner: string; status: "yes" | "no" | "unknown"; /** The author's own sentence. */ quote: string | null; kind: "works" | "mixed" | "broken" | "early" | "author" | "none"; yes: number; total: number; text: string };
export type ModInfo = {
  uid: string;
  source: string;
  name: string;
  summary: string;
  author: string;
  category: string;
  version: string | null;
  updated: string | null;
  listed: string | null;
  stars: number;
  likes: number;
  /** Downloads the listing site counted; 0 when it does not say. */
  downloads: number;
  licence: string | null;
  image: string | null;
  page: string;
  repoUrl: string;
  forge: string;
  repo: string;
  works: Works[];
  archived: boolean;
  /** A program that runs beside the game: the user gets it from its page. */
  beside: boolean;
  /** Its download holds a program, which Palm blocks unless the user allows it. */
  program: boolean;
};
export type Listed = ModInfo & { runners: Word[] };

export type Level = "pass" | "unknown" | "warn" | "block";
export type Finding = {
  level: Level;
  title: string;
  detail: string;
  risk: string;
  advice: string;
  files: string[];
  mods: string[];
  basis: "checked" | "testers" | "author" | "none";
  fix: string | null;
  /** About safety, not about whether the mod works. */
  security?: boolean;
  /** Someone else who says so. */
  by?: string;
};
export type Verdict = "green" | "yellow" | "red";
export type Report = { verdict: Verdict; findings: Finding[] };

export type Vise = { version: string | null; targetBuild: string | null; enabled: boolean; hasVicehook: boolean };
export type Runner = {
  exe: string;
  dir: string;
  isVodka: boolean;
  /** Vodka, Shadder, LMB, Suspect, Vodka Continued, Tequila or the exe's own name. */
  name: string;
  dataDir: string | null;
  version: string | null;
  nativeDir: string;
  nativeDirs: string[];
  nativeDisabled: string | null;
  vise: Vise | null;
  vicehookNative: boolean;
  running: boolean;
  warnings: string[];
  /** A mod folder the user chose, not an official runner. */
  custom: boolean;
};
export type Settings = {
  runnerExe: string | null;
  modsDir: string | null;
  gameDir: string | null;
  downloadDir: string;
  onboarded: boolean;
  sourcesOff: string[];
  /** Optional sources the user turned on. */
  sourcesOn: string[];
  links: ModInfo[];
  accent: string;
  reduceMotion: boolean;
  sounds: boolean;
  startPage: string;
  refreshOnStart: boolean;
  backupDays: number;
  deleteAfterInstall: boolean;
  autoUpdate: boolean;
  launcherExe: string | null;
  saveCopies: boolean;
  favourites: string[];
  /** The user's own named lists of mods, by uid. Not mod sets: they never switch anything. */
  lists: Record<string, string[]>;
  notes: Record<string, string>;
  seenCrash: number;
  /** Crash reports may be sent by themselves. Null until the user answered. */
  crashReports: boolean | null;
  targets: { exe: string; modsDir: string | null; launcherExe: string | null }[];
  /** Show the notice about game files each time Palm starts. */
  startupNotice: boolean;
  /** "auto" follows the Windows language. */
  language: "auto" | "en" | "de" | "zh";
  /** The runner's new place the user said "later" to. */
  moveSkipped: string | null;
  /** Agents may connect through palm --mcp at all. */
  agentsOn: boolean;
  /** Connected agents may change mods too. */
  agentsMayChange: boolean;
  /** VISE and ViceHook update only on their own button. */
  loadersByHand: boolean;
  /** Get a missing VISE or ViceHook with the mod that needs it, without asking. */
  fetchLoaders: boolean;
  /** Mod pages open in the user's own browser instead of Palm's window. */
  pagesInBrowser: boolean;
  /** The list of keys shows in the game. */
  keysInGame: boolean;
  /** Mods that come with a program may be downloaded. */
  allowPrograms: boolean;
  /** Mods let through one by one while the others stay blocked. */
  allowedPrograms: { uid: string; name: string; /** The mod may come, its program stays out. */ without?: boolean }[];
  /** The Windows key code that shows it, with its modifiers as in `keyCode`. */
  keysInGameKey: number;
};
/** A runner set up in Palm. The current one comes first. */
export type RunnerTarget = {
  exe: string;
  name: string;
  mods: number;
  current: boolean;
  dir: string | null;
  version: string | null;
  /** A test build, such as a release candidate. Its name then ends in " test". */
  test: boolean;
  running: boolean;
  modsDir: string | null;
  saves: string | null;
  error: string | null;
  warnings: string[];
};
export type CopyItem = {
  id: string;
  name: string;
  version: string | null;
  there: string | null;
  add: number;
  replace: string[];
  same: number;
  keep: string[];
  skipped: [string, string][];
  blocked: string | null;
};
/** A runner's saves: how many slots, and when the game last saved. */
export type RunnerSaves = { exe: string; name: string; saves: { slots: number; last: string | null } | null };
export type Copied = { id: string; name: string; undoSet: string | null; error: string | null };
/** `direct` starts the game itself; otherwise the launcher only opens. */
export type Launcher = { path: string; name: string; direct: boolean };
/** `runner`: whose saves these are, when that runner is still set up. */
export type SaveCopy = { id: string; runner: string | null; at: string; why: string; by_hand: boolean; size: number; settings: string[]; slots: { name: string; at: string | null }[] };
export type ModSets = { sets: { name: string; active: boolean; /** Names. */ mods: string[] }[]; paused: boolean };
/** The search for a mod that crashes the game. `left`: starts of the game still needed at most. `fixed` stays on all the time. */
export type Hunt = { state: "try" | "found" | "none"; run: number; left: number; on: string[]; all: number; suspects: number; found: string[]; fixed: string[] };
export type Suspect = { id: string | null; name: string; on: boolean };
export type Crash = { at: number; named: Suspect[]; newest: Suspect | null; /** Libraries in it that are none of the mods Palm sees, and whether each still lies beside the runner. */ strangers: [string, boolean][]; /** The game's own files are the likely cause. */ incomplete: boolean; /** Null when Palm has not seen the game run without a crash before. */ since: { at: number; mods: Changed[] } | null };
/** A mod that changed since the game last ran without a crash. `undo`: Palm can undo that. */
export type Changed = { id: string; name: string; kind: "new" | "updated" | "on"; from: string | null; to: string | null; undo: boolean };
/** The last session and the latest save. What is not known is null. Times are Unix seconds. */
export type Played = {
  running: boolean;
  start: number | null;
  /** The game was saved after Palm closed: what Palm saw of it ends here. */
  seen: number | null;
  /** When it ended, or was last seen. */
  at: number | null;
  /** The end was not seen, so it lasted at least this long. */
  atLeast: boolean;
  runner: string | null;
  save: { name: string; at: string | null; /** As the game's load menu shows it, before rounding. */ progress: number | null } | null;
};
export type SiteNews = { uid: string; state: "started" | "progress" | "paused" | "done" | "failed" | "refused" | "program" | "closed"; path: string | null; got: number; total: number | null };
export type PageFile = { file: string; version: string; size: string };
/** The newest whole mod on its page, and newer files that look like fixes for it. */
export type ToPick = { whole: PageFile; fixes: PageFile[]; have: boolean };
export type NewFile = { path: string; name: string; size: number; sure: boolean };
export type SourceInfo = { id: string; name: string; home: string; access: string; browsable: boolean; checked: string; optional: boolean };
/** The runner is somewhere else now and its mods are still tracked in the old folder. `gone`: no runner is left there. */
export type MoveOffer = { from: string; to: string; fromDir: string; toDir: string; name: string; version: string | null; mods: number; gone: boolean };
export type MovePart = "loaders" | "mods" | "settings" | "other";
/** What a move would copy. `names`: mods by name, or files by their place in the folder. */
export type MovePreview = { parts: { part: MovePart; files: number; names: string[] }[]; there: number; differs: number; missing: number; bytes: number };
/** The last move, while it can be undone. */
export type MoveDone = { fromDir: string; toDir: string; name: string; version: string | null; mods: number; copied: number; oldThere: boolean };

/** A mod in the game's own folder. `kind`: it took the place of a library there, is a loader, or an .asi. `id` opens its settings. */
export type GameMod = { id: string; name: string; kind: "stand-in" | "loader" | "plugin"; lib: string; original: string | null; version: string | null; settings: string[]; files: string[]; folder: string; listed: ModInfo | null };

/** The Americas Launcher's list of shared save folders names one for the runner that is gone; `new` is where it is now. */
export type SharedSaves = { file: string; name: string; old: string; new: string };

export type Boot = {
  shared: SharedSaves | null;
  moved: MoveOffer | null;
  moveDone: MoveDone | null;
  settings: Settings;
  version: string;
  /** The short git commit of this build, empty without git. */
  commit: string;
  /** https://github.com/owner/name of the copy's source; empty when unknown. */
  repo: string;
  dataDir: string;
  runner: Runner | null;
  runnerError: string | null;
  launcher: Launcher | null;
  gameBuild: string | null;
  gameError: string | null;
  sources: SourceInfo[];
  notice: string | null;
  targets: RunnerTarget[];
  showNotes: boolean;
  /** The notice that Palm supports Vodka Continued was not read yet. */
  showVodka: boolean;
  /** The developer's word about virus warnings was not read yet. */
  showWarnings: boolean;
  /** The Windows account name, for the welcome on Home. */
  userName: string | null;
  /** This palm.exe, for connecting an AI agent. */
  exe: string;
};
export type Candidate = { path: string; foundBy: string; version: string | null; test: boolean };
export type SourceState = { id: string; count: number; fetchedAt: number | null; stale: string | null; error: string | null };
export type Catalogue = { mods: Listed[]; sources: SourceState[] };
export type Asset = { name: string; url: string; size: number; sha256: string | null; unusable: string | null; recommended: boolean };
export type Release = { tag: string; notes: string; at: string | null; prerelease: boolean; assets: Asset[] };
export type Item = {
  id: string;
  info: ModInfo;
  version: string | null;
  file: string;
  path: string;
  sha256: string | null;
  size: number;
  received: number;
  state: "queued" | "active" | "paused" | "done" | "failed";
  error: string | null;
  speed: number;
  added: string;
};
export type Slot = "native" | "plugin" | "script";
export type PlannedFile = { src: string; root: string; rel: string; size: number; slot: Slot | null; keepExisting: boolean };
export type Place = "auto" | "native" | "plugin";
export type Plan = {
  files: PlannedFile[];
  variants: string[];
  /** The game's own archives this mod would replace, and whether the user agreed. */
  game: string[];
  replaceGame: boolean | null;
  variant: string | null;
  skipped: [string, string][];
  framework: string | null;
  /** The download is a program as a whole, kept in a folder of its own. */
  alone: boolean;
  /** Folders of textures and models that can be left out. */
  parts: Part[];
  /** The folders the user left out, also those this version does not have. */
  leftOut: string[];
  /** It can go on top of the installed mod, and what the user said to that. */
  canAdd: boolean;
  add: boolean | null;
};
/** `new`: was not there when the user last chose. */
export type Part = { dir: string; files: number; size: number; left: boolean; new: boolean };
export type Review = {
  token: string;
  info: ModInfo;
  version: string | null;
  asset: string;
  plan: Plan;
  targets: string[];
  report: Report;
  installed: string | null;
  /** Programs in it that are left out so far, and that the user has not decided about. */
  ask: Assessed[];
};
export type RecFile = { path: string; sha256: string; slot: Slot | null; backup: string | null; game: boolean };
export type Rec = {
  id: string;
  info: ModInfo;
  version: string | null;
  asset: string;
  runnerDir: string;
  installedAt: string;
  updatedAt: string;
  files: RecFile[];
  needs: string[];
  framework: string | null;
  adopted: boolean;
  report: Report | null;
  /** The user keeps this version: left out of "Update all", an update asks first. */
  keep: boolean;
  /** Palm found its files changed since install. */
  selfBuilt: boolean;
  /** Another repository updates come from, such as a fork. */
  updateFrom: ModInfo | null;
  /** Folders the user left out, also on updates. */
  leftOut: string[];
  /** A fix was added on top: the version the whole mod came in. */
  whole: string | null;
};
/** VISE or ViceHook: a loader mods run on, shown as one package. */
export type Foundation = {
  id: "vise" | "vicehook";
  uid: string;
  name: string;
  present: boolean;
  enabled: boolean;
  version: string | null;
  /** The record, when Palm installed it. */
  record: string | null;
  files: string[];
  /** Installed mods that need it. */
  neededBy: string[];
  /** ViceHook only: VISE brings its own copy. */
  viaVise: boolean;
  /** Suspect's launcher brings and switches this VISE: Palm only shows it. */
  fixed: boolean;
  /** VISE in Suspect only: what is wrong with it. Empty: Palm looked and found nothing. */
  checks: SuspectCheck[] | null;
  /** The in-game menus and keys this loader brings. */
  menus: LoaderMenu[];
};
export type SuspectCheck = { id: "other" | "gone" | "switch" | "mixed" | "taken" | "part" | "conflict" | "off" | "old"; name: string; have: string; need: string };
/** A menu or key a loader brings. `file` is null for a key without a file, such as plugin reload. `chosen`: read from its settings, not the default. */
export type LoaderMenu = { name: string; file: string | null; enabled: boolean; key: string; chosen: boolean };
/** One key a mod uses. `origin`: read from its settings, a loader's menu, or named in its description. */
export type KeyUse = { key: string; action: string; origin: "settings" | "loader" | "text" | "runner"; file: string | null; path: string | null; editable: boolean; off: boolean; /** Works only in the mod's own menu or map. */ inside: boolean; /** Controller buttons, not a key. */ pad: boolean; /** Palm can switch it off in the mod's settings. */ can: boolean; /** Palm knows what to write to switch it on again. */ back: boolean };
/** `uid` and `record` are "runner" for the runner's own keys. `idleFile`: its bindings.ini while keyboard and mouse controls are off. */
export type ModKeys = { uid: string; name: string; record: string | null; on: boolean; keys: KeyUse[]; idleFile: string | null };
export type DeckKind = { name: string; cols: number; rows: number };
/** `image`: a picture as a data address. `start`: a program the button opens instead of pressing a key. */
export type DeckFace = { key: string; image: string; start?: string | null };
/** `app`: Elgato's app is on this PC. `plugin`: Palm's part in it, `old` when Palm brings a newer one. `slots`: null until a deck was set up. `dim`: keys of mods that are off stay, greyed out. `linked`: the profile belongs to the runner in use; null while there is no profile. */
export type DeckStatus = { app: boolean; found: DeckKind[]; decks: DeckKind[]; plugin: "here" | "old" | null; slots: (string | null)[] | null; removed: string[]; pages: number; dim: boolean; launchers: { path: string; name: string }[]; linked: boolean | null };
/** One line of the game's controls, in its file's own words, with its keys. */
export type Control = { name: string; keys: string[] };
/** The user's keyboard layouts, the one in use first, and the game's own controls when a file states them. */
export type Board = { layouts: { tag: string; caps: Cap[] }[]; game: Control[] };
/** A finding of the folder check, with the one way out Palm offers. */
export type Spot = {
  kind: "twice" | "nowhere";
  title: string;
  detail: string;
  files: string[];
  fix: { action: "park"; path: string } | { action: "move"; path: string; to: string } | { action: "get"; uid: string; name: string };
};
export type Installed = { record: Rec; state: "on" | "off" | "partly" | "fixed" | "damaged"; /** The runner loads it now. */ active: boolean; /** Why one that is switched on is not loaded. */ idle: string | null; health: Report; runners: Word[]; options: string[] };
/** A mod's own programs, which Palm installs but never starts. */
export const programs = (r: Rec) => r.files.map((f) => f.path).filter((p) => /\.(exe|msi|msix|scr|com|pif)$/i.test(p));
/** Is the mod a program with a folder of its own, and nothing in the game? */
export const isProgram = (r: Rec) => programs(r).length > 0 && r.files.every((f) => /[\\/]programs[\\/]mod-/i.test(f.path));
export type Preview = { remove: string[]; restore: string[]; changed: string[]; missing: string[]; kept: string[]; dependents: string[] };
/** The mod a file nobody manages was recognised as. `exact`: its checksum matches a release. */
export type Hit = { uid: string; name: string; version: string | null; exact: boolean };
export type Loose = { name: string; path: string; slot: Slot; enabled: boolean; size: number; shadowed: boolean; /** The runner loads it now. */ active: boolean; owner: string | null; known: Hit | null; /** The version the file itself states. */ stated: string | null };
export type Backup = { id: string; label: string; at: string; files: { target: string; copy: string }[]; record: unknown };
export type Update = { tag: string; at: string | null; kept: boolean };
/** `updates` waits for "Update all"; `kept` are hints for mods whose version the user keeps. */
export type Updates = { updates: Record<string, Update>; errors: string[]; kept?: Record<string, Update> };
export type From = { download: string } | { file: string } | { page: { uid: string; path: string } };
/** An install that failed, or whose check found something worth asking about. */
export type Problem = { at: string; uid: string; name: string; version: string | null; source: string; page: string; error: string | null; findings: Finding[] };
/** What "Ask an AI" puts in its request; the user's folder name is left out. */
export type AiContext = { diagnostics: string; log: string[]; problems: Problem[] };
/** The GitHub sign-in; the token itself never reaches the interface. */
export type GitHub = { login: string | null; device: boolean; dropped: boolean };

// ---- Community modpacks, as in src-tauri/src/modpacks.rs

export type PackRunner = { kind: "specific" | "custom" | "universal" | ""; name: string; /** Where to get a custom runner. */ link: string };
/** `programs`: what the pack's creator says about programs in it. `version` null: always the newest. */
export type PackMod = { uid: string; name: string; version: string | null; programs: { file: string; why: string }[] };
export type PackDraft = { name: string; about: string; runner: PackRunner; intensity: string; mods: PackMod[] };
export type PackChange = { version: number; at: string; note: string; changes: { added: string[]; removed: string[]; changed: { name: string; from: string | null; to: string | null }[]; info: string[] } };
/** `mods` and `history` come only with a pack opened by itself. */
export type Pack = PackDraft & { id: string; creator: string; version: number; created: string; updated: string; count: number; programs: number; faces: string[]; stars: number; history: PackChange[] };
/** Palm's own stars: how many each mod has, and which mods and modpacks the user starred. */
export type Stars = { stars: Record<string, number>; mine: string[] };
export type PackStep = { uid: string; act: "install" | "update" | "have" | "newer" | "kept" | "gone"; have: string | null };
export type PackOpen = {
  pack: Pack;
  mine: boolean;
  /** Does the runner in use fit? "custom" and "unknown": only the user can say. */
  fit: { state: "fits" | "none" | "other" | "needsCustom" | "custom" | "unknown"; runner: string; switchTo: string | null };
  steps: PackStep[];
  here: PackHere | null;
  /** Installed mods an earlier version brought that are no longer in it. */
  leaving: { id: string; name: string }[];
};
export type PackHere = { id: string; name: string; version: number; runnerDir: string; at: string; added: string[]; missing: string[] };
/** `latest` null: not known right now. */
export type PackFollowed = PackHere & { latest: number | null; gone: boolean };
export type PackProgram = { file: string; size: number; kind: "setup" | "runtime" | "updater" | "converter" | "settings" | "launcher" | "unknown"; place: "alone" | "inside" | "beside"; /** The mod author's own words. */ said: string | null; /** Only an installer: Palm does its work, so nobody has to decide about it. */ left_out: boolean };
/** What Palm found out about a program in a download, without starting it. */
export type Assessed = Omit<PackProgram, "left_out"> & { sha256: string; class: "high" | "unverified" | "expected"; signer: string | null; /** What it is able to do. */ can: string[]; /** Signs of malware. */ signs: string[] };
/** What a mod's download holds. "later": only known once downloaded. "hand": the user downloads it on its site. */
export type Scan = { state: "clean" | "programs" | "later" | "hand" | "gone" | "failed"; why: string | null; version: string | null; size: number; sha256: string | null; programs: PackProgram[]; odd: { file: string; why: string; /** Palm does not install it. */ left_out: boolean }[]; allowed: boolean };

export const api = {
  packsList: (q: string, runner: string, intensity: string, sort: string, page: number) => invoke<{ packs: Pack[]; more: boolean; total: number }>("packs_list", { q, runner, intensity, sort, page }),
  stars: () => invoke<Stars>("stars"),
  starsMine: () => invoke<Stars>("stars_mine"),
  /** Give a mod or a modpack a star, or take it back. Returns how many it has now. */
  star: (target: string, on: boolean) => invoke<number>("star", { target, on }),
  packsMine: () => invoke<{ name: string; packs: Pack[] }>("packs_mine"),
  packsHere: () => invoke<PackFollowed[]>("packs_here"),
  packOpen: (id: string) => invoke<PackOpen>("pack_open", { id }),
  packScan: (uid: string, version: string | null) => invoke<Scan>("pack_scan", { uid, version }),
  /** With `id`, a new version of the user's own pack, made from version `base`. */
  packPublish: (draft: PackDraft, name: string, id: string | null, base: number | null, note: string) => invoke<Pack>("pack_publish", { draft, name, id, base, note }),
  packDelete: (id: string) => invoke<void>("pack_delete", { id }),
  packDone: (id: string, name: string, version: number, added: string[], missing: string[]) => invoke<void>("pack_done", { id, name, version, added, missing }),
  packForget: (id: string) => invoke<void>("pack_forget", { id }),
  /** The creator's key; with `set`, use that one and return its creator's name. */
  packKey: (set?: string) => invoke<string>("pack_key", { set: set ?? null }),
  boot: () => invoke<Boot>("boot"),
  dismissNotice: () => invoke<void>("dismiss_notice"),
  /** Let the program in this one mod through; with a path, only in that file of the user's own. */
  /** With `without`, the mod may come and its program stays out. */
  allowProgram: (uid: string, path: string | undefined, without: boolean) => invoke<void>("allow_program", { uid, path, without }),
  saveSettings: (settings: Settings) => invoke<Boot>("save_settings", { settings }),
  forgetTarget: (exe: string) => invoke<Boot>("forget_target", { exe }),
  /** `test` says which slot it was chosen for: the stable or the test build. */
  addTarget: (exe: string, test?: boolean) => invoke<Boot>("add_target", { exe, test: test ?? null }),
  setRunnerTest: (exe: string, test: boolean) => invoke<Boot>("set_runner_test", { exe, test }),
  palmNotes: (fresh = false) => invoke<Release[]>("palm_notes", { fresh }),
  notesSeen: () => invoke<void>("notes_seen"),
  warningsSeen: () => invoke<void>("warnings_seen"),
  vodkaSeen: () => invoke<void>("vodka_seen"),
  gameMods: () => invoke<GameMod[]>("game_mods"),
  movePreview: (from: string, to: string) => invoke<MovePreview>("move_preview", { from, to }),
  moveRunner: (from: string, to: string, parts: MovePart[]) => invoke<Boot>("move_runner", { from, to, parts }),
  moveUndo: () => invoke<Boot>("move_undo"),
  moveKeep: () => invoke<Boot>("move_keep"),
  shareSaves: () => invoke<Boot>("share_saves"),
  copyPreview: (from: string, to: string) => invoke<CopyItem[]>("copy_preview", { from, to }),
  copyMods: (from: string, to: string, ids: string[]) => invoke<Copied[]>("copy_mods", { from, to, ids }),
  runnerSaves: () => invoke<RunnerSaves[]>("runner_saves"),
  savesMissingMods: (from: string, to: string) => invoke<{ id: string; name: string }[]>("saves_missing_mods", { from, to }),
  importSaves: (from: string, to: string) => invoke<void>("import_saves", { from, to }),
  copyUndo: (to: string, done: Copied[]) => invoke<string[]>("copy_undo", { to, done }),
  findFolders: () => invoke<{ games: Candidate[]; runners: Candidate[] }>("find_folders"),
  /** The list from last time, at once; null when there is none or a newer one is loaded. */
  catalogueKept: () => invoke<Catalogue | null>("catalogue_kept"),
  catalogue: (fresh: boolean) => invoke<Catalogue>("catalogue", { fresh }),
  releases: (uid: string, fresh = false) => invoke<Release[]>("releases", { uid, fresh }),
  readme: (uid: string) => invoke<string>("readme", { uid }),
  pictures: (uid: string) => invoke<string[]>("pictures", { uid }),
  precheck: (uid: string) => invoke<Report>("precheck", { uid }),
  addLink: (link: string) => invoke<Listed>("add_link", { link }),
  removeLink: (uid: string) => invoke<void>("remove_link", { uid }),
  /** Check listings that are new or changed; true when the catalogue should be read again. */
  verifyListings: () => invoke<boolean>("verify_listings"),
  /** Without a file name, the app picks the best one for Vodka. */
  download: (uid: string, tag?: string, asset?: string) =>
    invoke<{ id: string | null; manual: string | null; site: boolean; choices: Asset[]; tag: string | null }>("download", { uid, tag, asset }),
  /** Show the mod's own page in a window; the file the user downloads there arrives as a "site" event. */
  siteOpen: (uid: string) => invoke<void>("site_open", { uid }),
  siteClose: () => invoke<void>("site_close"),
  wanted: () => invoke<string | null>("wanted"),
  siteSay: (text: string) => invoke<void>("site_say", { text }),
  sitePick: (uid: string) => invoke<ToPick | null>("site_pick", { uid }),
  downloads: () => invoke<Item[]>("list_downloads"),
  downloadAction: (id: string, action: "start" | "pause" | "cancel" | "clear" | "clear-files") =>
    invoke<void>("download_action", { id, action }),
  prepare: (from: From) => invoke<Review>("prepare", { from }),
  /** Without `leftOut`, the folders to leave out stay as they are. */
  choose: (token: string, variant: string | null, place: Place, replaceGame: boolean | null, leftOut?: string[], add?: boolean) => invoke<Review>("choose", { token, variant, place, replaceGame, leftOut, add }),
  discard: (token: string) => invoke<void>("discard", { token }),
  install: (token: string, accepted: boolean) => invoke<Rec>("install", { token, accepted }),
  installed: () => invoke<Installed[]>("installed"),
  /** These mods still work after the game changed version. */
  stillWorks: (ids: string[]) => invoke<void>("still_works", { ids }),
  uninstallPreview: (id: string) => invoke<Preview>("uninstall_preview", { id }),
  uninstall: (id: string, removeChanged: boolean) => invoke<string[]>("uninstall", { id, removeChanged }),
  setEnabled: (id: string, on: boolean) => invoke<void>("set_enabled", { id, on }),
  /** Without `fresh`, answers up to half an hour old will do: GitHub answers only so many questions an hour. */
  checkUpdates: (fresh: boolean) => invoke<Updates>("check_updates", { fresh }),
  setKeep: (id: string, keep: boolean) => invoke<Rec>("set_keep", { id, keep }),
  renameMod: (id: string, name: string) => invoke<Rec>("rename_mod", { id, name }),
  mergeMods: (into: string, from: string[]) => invoke<Rec>("merge_mods", { into, from }),
  ownMatches: (id: string) => invoke<ModInfo[]>("own_matches", { id }),
  linkMod: (id: string, uid: string) => invoke<Rec>("link_mod", { id, uid }),
  /** A GitHub link, or null for the mod's own listing. */
  setSource: (id: string, link: string | null) => invoke<Rec>("set_source", { id, link }),
  modFiles: () => invoke<Loose[]>("mod_files"),
  foundations: () => invoke<Foundation[]>("foundations"),
  placeCheck: () => invoke<Spot[]>("place_check"),
  moveFile: (path: string) => invoke<void>("move_file", { path }),
  toggleFile: (path: string, on: boolean) => invoke<void>("toggle_file", { path, on }),
  toggleVise: (on: boolean) => invoke<void>("toggle_vise", { on }),
  /** Turn the menu switch of Suspect's launcher off, so it leaves the VISE Palm looks after alone. */
  suspectKeepOff: () => invoke<void>("suspect_keep_off"),
  /** Manage files put there by hand, as one mod. */
  adopt: (paths: string[]) => invoke<Rec>("adopt", { paths }),
  adoptBase: (id: string) => invoke<Rec>("adopt_base", { id }),
  keybindings: () => invoke<ModKeys[]>("keybindings"),
  switchKeys: (id: string, uses: KeyUse[], on: boolean) => invoke<void>("keys_switch", { id, uses: uses.map((u) => [u.path, u.action]), on }),
  /** The list of keys in the game: switch it, or choose its key by key code. Null: this runner cannot show it. */
  keysInGame: (set?: boolean, key?: number) => invoke<{ on: boolean; key: string } | null>("keys_in_game", { set: set ?? null, key: key ?? null }),
  keyboard: () => invoke<Board>("keyboard"),
  /** ViceHook's own keys, console or plugin reload: off, or on again. */
  hookKeys: (on: boolean, name: string) => invoke<void>("vicehook_keys", { on, name, key: null }),
  hookKey: (name: string, key: number) => invoke<void>("vicehook_keys", { on: null, name, key }),
  /** The Stream Deck on this PC, and what is on it. */
  deck: () => invoke<DeckStatus>("stream_deck"),
  deckSave: (layout: { slots: (string | null)[]; removed: string[]; faces: Record<string, DeckFace>; more: string; back: string; pages: number; dim: boolean }) => invoke<void>("stream_deck_save", { layout }),
  deckInstall: () => invoke<void>("stream_deck_install"),
  /** Saves the deck as a profile file with ordinary buttons. `pages`: a key's id, "more" or "back" for every button. */
  deckExport: (deck: string, pages: (string | null)[][]) => invoke<void>("stream_deck_export", { deck, pages }),
  /** The program's own icon as an .ico or .png file, empty when it has none. */
  programIcon: (path: string) => invoke<ArrayBuffer>("program_icon", { path }),
  /** Ties the profile to the runner; Elgato's app restarts for it. */
  deckLink: () => invoke<void>("stream_deck_link"),
  restart: () => invoke<void>("restart_app"),
  backups: () => invoke<Backup[]>("backups"),
  restore: (id: string) => invoke<void>("restore_backup", { id }),
  purge: (days: number) => invoke<number>("purge_backups", { days }),
  log: () => invoke<string>("log_tail"),
  diagnostics: () => invoke<string>("diagnostics"),
  clearCache: () => invoke<void>("clear_cache"),
  /** `must`: this Palm is too old to go on without it. `failed`: it was tried, and this is still the old Palm. */
  appUpdate: () => invoke<{ version: string; must: boolean; installed: boolean; failed: boolean } | null>("app_update"),
  installAppUpdate: () => invoke<void>("app_update_install"),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  /** What Windows Security said about the last download of this mod it blocked. */
  blocked: (uid: string) => invoke<Blocked | null>("blocked", { uid }),
  /** Makes the blocked file an exclusion in Windows Security. Windows asks for permission. */
  allowBlocked: (uid: string) => invoke<void>("allow_blocked", { uid }),
  /** Has Windows Security fetch its newest definitions. True when newer ones came. */
  defenderUpdate: () => invoke<boolean>("defender_update"),
  openProtectionHistory: () => invoke<void>("open_protection_history"),
  reveal: (path: string) => invoke<void>("reveal", { path }),
  startGame: () => invoke<void>("start_game"),
  saves: () => invoke<SaveCopy[]>("save_list"),
  /** False when nothing changed since the newest copy. */
  saveNow: () => invoke<boolean>("save_now"),
  restoreSave: (id: string, settings = false) => invoke<void>("save_restore", { id, settings }),
  forgetSave: (id: string) => invoke<void>("save_forget", { id }),
  modSets: () => invoke<ModSets>("mod_sets"),
  setAction: (action: "save" | "use" | "delete" | "rename" | "off" | "back", name = "", to = "") => invoke<void>("set_action", { action, name, to }),
  hunt: () => invoke<Hunt | null>("hunt_state"),
  /** `ran` and `crashed` answer a try; `stop` puts every mod back, `done` leaves the found one off. */
  huntAction: (action: "start" | "ran" | "crashed" | "undo" | "stop" | "done") => invoke<void>("hunt_action", { action }),
  lastCrash: () => invoke<Crash | null>("last_crash"),
  undoSince: () => invoke<void>("undo_since"),
  lastPlayed: () => invoke<Played>("last_played"),
  optionFiles: (id: string) => invoke<string[]>("options_list", { id }),
  readOptions: (id: string, path: string) => invoke<string>("options_read", { id, path }),
  writeOptions: (id: string, path: string, was: string, now: string) => invoke<void>("options_write", { id, path, was, now }),
  browserFiles: (uid: string, since: number) => invoke<NewFile[]>("browser_files", { uid, since }),
  aiContext: () => invoke<AiContext>("ai_context"),
  reportState: () => invoke<Reports>("report_state"),
  /** Collect and clean everything a report holds. Nothing is sent. */
  reportMake: (draft: Draft, window: string[]) => invoke<Made>("report_make", { draft, window }),
  reportSend: (report: Made) => invoke<Sent>("report_send", { report }),
  /** Send what waits. Returns how many still wait. */
  /** What was sent from this PC, with the answers when the inbox can be reached. */
  reportMail: () => invoke<Mail>("report_mail"),
  reportAnswer: (key: string, text: string) => invoke<Chat>("report_answer", { key, text }),
  reportReopen: (key: string, text: string) => invoke<Chat>("report_reopen", { key, text }),
  reportSeen: (key: string, upto: number) => invoke<Chat>("report_seen", { key, upto }),
  reportRetry: () => invoke<number>("report_retry"),
  reportDrop: (key: string) => invoke<void>("report_drop", { key }),
  reportSave: (report: Made) => invoke<string>("report_save", { report }),
  github: () => invoke<GitHub>("github_state"),
  githubSignIn: (token: string) => invoke<GitHub>("github_sign_in", { token }),
  githubSignOut: () => invoke<GitHub>("github_sign_out"),
  githubDeviceStart: () => invoke<{ userCode: string; uri: string }>("github_device_start"),
  githubDeviceWait: () => invoke<GitHub>("github_device_wait"),
  githubDeviceCancel: () => invoke<void>("github_device_cancel"),
};

export const pickFolder = (title: string) => open({ directory: true, title }) as Promise<string | null>;
export const pickRunner = async () => {
  const exe = (await open({ title: t("Choose Shadder's engine\\shadder-v11-engine.exe, larp-launcher.exe, vodka-continued-launcher.exe, tequila-launcher.exe, or Suspect's launcher"), filters: [{ name: "Runner", extensions: ["exe"] }] })) as string | null;
  return exe;
};
export const pickLauncher = () =>
  open({ title: t("Choose the launcher you start the game with"), filters: [{ name: t("Programs"), extensions: ["exe"] }] }) as Promise<string | null>;
export const MOD_FILES = ["zip", "rar", "7z", "asi", "dll", "luau", "rpf", "exe", "msi"];
export const pickMod = () =>
  open({
    title: t("Choose a mod file"),
    filters: [{ name: "Mods", extensions: MOD_FILES }],
  }) as Promise<string | null>;

/** Pictures load through the app, which caches them and checks they are pictures. Lists take a copy of the given width. */
export const thumb = (url: string, width?: number) =>
  `http://thumb.localhost/?${width ? `s${width}` : "u"}=` + [...new TextEncoder().encode(url)].map((b) => b.toString(16).padStart(2, "0")).join("");

export const size = (n: number) =>
  n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(0)} KB` : n < 1073741824 ? `${(n / 1048576).toFixed(1)} MB` : `${(n / 1073741824).toFixed(2)} GB`;

export const day = (s: string | null) =>
  s ? new Date(s).toLocaleDateString(locale(), { day: "numeric", month: "short", year: "numeric" }) : t("unknown");

export const ago = (s: string | number | null) => {
  if (!s) return t("unknown");
  const sec = (Date.now() - (typeof s === "number" ? s * 1000 : Date.parse(s))) / 1000;
  const f = new Intl.RelativeTimeFormat(locale(), { numeric: "auto" });
  for (const [unit, n] of [["year", 31536000], ["month", 2592000], ["day", 86400], ["hour", 3600], ["minute", 60]] as const)
    if (sec >= n) return f.format(-Math.floor(sec / n), unit);
  return t("just now");
};

/** A length of time, such as "1 hr 5 min". */
export const lasted = (sec: number) => {
  const min = Math.floor(sec / 60);
  if (min < 1) return t("Less than a minute");
  const f = (n: number, unit: string) => new Intl.NumberFormat(locale(), { style: "unit", unit, unitDisplay: "short" }).format(n);
  return [min >= 60 && f(Math.floor(min / 60), "hour"), min % 60 > 0 && f(min % 60, "minute")].filter(Boolean).join(" ");
};

export const CATEGORIES: Record<string, string> = {
  fun: en("Gameplay"),
  graphics: en("Visuals"),
  vehicles: en("Vehicles"),
  characters: en("Characters"),
  audio: en("Audio & radio"),
  maps: en("Maps & places"),
  menus: en("Trainers"),
  hooks: en("Loaders"),
  fixes: en("Fixes"),
  multiplayer: en("Multiplayer"),
  saves: en("Saves"),
  tools: en("Developer tools"),
  other: en("Other"),
  unsorted: en("Other"),
};
export const SOURCES: Record<string, string> = { portwatch: "PortWatch", github: "GitHub", gta6mods: "GTA6-Mods.io", gta6modsfr: "GTA6-Mods.fr", gtahub: "GTAHub", aviary: "aVIary", libertycity: "LibertyCity", vicemods: "ViceMods", link: en("Your link"), file: en("From your PC") };
export const VISE = "github:letilav0/vise";
export const VICEHOOK = "github:0x000null/vicehook";
/** "0.7.6 · 428925b": the commit tells a self-built copy from an official one. */
export const versionText = (b: Boot) => (b.commit ? `${b.version} · ${b.commit}` : b.version);
/** What the user writes in "Report a problem". */
export type Draft = { key: string; title: string; category: string; description: string; steps: string; expected: string; actual: string; frequency: string; error: string };
/** A finished report, ready to look through and send. */
export type Made = Draft & { version: string; build: string; os: string; runner: string; fingerprint: string; files: Record<string, string> };
export type Sent = { key: string; id: string; at: string; title: string; version: string; fingerprint: string };
/** One report's messages; `dev` are from Palm's developer, `seen` says when the other side opened it. */
export type Chat = { key: string; id: string; status: string; fixedIn: string; /** The user asked to open it again and has no answer yet. */ reopen: boolean; messages: { n: number; at: string; dev: boolean; text: string; seen: string; reopen: boolean }[] };
export type Mail = { sent: Sent[]; chats: Chat[]; error: string | null };
export const unread = (c: Chat) => c.messages.filter((m) => m.dev && !m.seen).length;
export type Reports = { /** An inbox is set up for this Palm. */ ready: boolean; sent: Sent[]; waiting: Sent[]; /** The error Palm itself stopped at last time. */ crash: string | null };
