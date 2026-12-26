import { useState, type ReactNode } from "react";
import { Bug, ChevronDown, ChevronsDownUp, Cpu, Download, Info, Layers, Rocket, Search, TriangleAlert, Wrench, X } from "lucide-react";
import { Button, Empty, Head, Tabs, useStore, type Page } from "../ui";
import { en, t, tn } from "../i18n";

type Entry = {
  id: string;
  q: string;
  a: string;
  steps?: string[];
  /** A warning or a limit worth seeing. */
  note?: string;
  /** Places in Palm the answer talks about: the name on screen, the page, and its tab or tool. */
  go?: [name: string, page: Page, view?: string][];
};

/** Every answer describes what Palm does today. Change it together with the feature. */
const HELP: { id: string; name: string; icon: ReactNode; list: Entry[] }[] = [
  {
    id: "start",
    name: en("Getting started"),
    icon: <Rocket size={19} aria-hidden />,
    list: [
      {
        id: "palm",
        q: en("What is Palm?"),
        a: en("A mod manager for GTA VI on PC. Palm finds mods, checks them against your setup, installs them into your runner, keeps them up to date and can undo what it changed."),
        note: en("Palm does not include or download GTA VI. You supply your own game files."),
      },
      {
        id: "setup",
        q: en("How do I set up Palm for the first time?"),
        a: en("Palm opens its setup by itself the first time. You can open it again at any time."),
        steps: [
          en("In Settings, Folders, press Open setup."),
          en("Press Find my folders. Palm looks for your runner and your game on every drive."),
          en("Choose the right ones from the list, or press Browse."),
          en("Get VISE and ViceHook on the next screen if your mods need them. You can also skip this."),
        ],
        go: [[en("Folders"), "settings", "folders"]],
      },
      {
        id: "game",
        q: en("Which folder is my game folder?"),
        a: en("The one that holds the game's own program, not your runner's folder. Palm reads your game version there and changes it only when you let a mod replace game files."),
        go: [[en("Folders"), "settings", "folders"]],
      },
      {
        id: "first",
        q: en("How do I install my first mod?"),
        a: en("One click does it. Palm asks only when there is something to decide."),
        steps: [
          en("Close the game."),
          en("Open Discover and choose a mod."),
          en("Press Install and wait for the tick."),
          en("Start the game. Mods load when it starts."),
        ],
        go: [[en("Discover"), "discover"]],
      },
      {
        id: "safe",
        q: en("How does Palm protect my setup?"),
        a: en("Palm copies every file before it replaces or removes it, and keeps a journal, so an install cut off by a crash is undone at the next start. Microsoft Defender checks every download first, and Palm never runs programs that come with a mod. Settings, Backups can undo changes."),
        note: en("A clean check is no proof of safety. Mods run with full access to your PC, so install only from authors you trust."),
        go: [[en("Backups"), "settings", "backups"]],
      },
    ],
  },
  {
    id: "install",
    name: en("Installing mods"),
    icon: <Download size={19} aria-hidden />,
    list: [
      {
        id: "auto",
        q: en("How does automatic installation work?"),
        a: en("Palm downloads the file that fits your runner, compares it with its checksum where one is published, has Microsoft Defender check it, looks for conflicts and puts the files in place. It stops only for a conflict, a missing loader or mod, a choice between versions, or a security question."),
      },
      {
        id: "manual",
        q: en("Why do I sometimes have to press Download myself?"),
        a: en("Some sites let people download, but not programs, and Palm respects that. If the mod's page names its own GitHub repository, Palm downloads from there instead."),
        steps: [
          en("Palm opens the mod's page in a window. Press Download there."),
          en("Palm checks the file, installs it and closes the window."),
          en("If the page does not work there, press Use my browser. Palm then waits for the file in your Downloads folder."),
          en("To always use your browser, for example because it can translate pages, turn on Open mod pages in my browser in Settings, Mod sources."),
        ],
      },
      {
        id: "file",
        q: en("How do I install a mod file I already have?"),
        a: en("Drop the file anywhere on Palm, or press Install from file in Your mods. Palm opens ZIP, 7Z and RAR archives and single .asi, .dll, .luau and .rpf files, and checks them like any download."),
        go: [[en("Your mods"), "installed", "all"]],
      },
      {
        id: "several",
        q: en("Can I install several mods at once?"),
        a: en("Yes. Press Install on each one. Two download at a time, the others wait their turn, and Palm places their files one mod after another."),
        go: [[en("Downloads"), "downloads"]],
      },
      {
        id: "where",
        q: en("Where are my downloaded mods stored?"),
        a: en("Downloads go to the download folder, which you can change in Settings, Folders. Installed files go into your runner's own folders: open a mod in Your mods, then Advanced, to see each one."),
        note: en("To save space, turn on Delete the download after installing in Settings, Behaviour."),
        go: [[en("Downloads"), "downloads"], [en("Folders"), "settings", "folders"], [en("Behaviour"), "settings", "behaviour"]],
      },
      {
        id: "conflict",
        q: en("What happens if two mods conflict?"),
        a: en("Palm stops before it changes anything and says which mod and which files are affected."),
        steps: [
          en("Same files: keep the mod you have, or uninstall it first and then install the new one."),
          en("Same key: open one of the mods in Your mods and change the key in Mod settings."),
          en("The author names the other mod as incompatible: switch one of them off."),
        ],
        note: en("Palm cannot see two mods changing the same thing while the game runs, or keys fixed inside a mod's code."),
        go: [[en("Key bindings"), "keys"]],
      },
      {
        id: "colours",
        q: en("What do the colours of the check mean?"),
        a: en("Green: Palm found no problem, and testers got the mod running on the runner in use. Grey: Palm found no problem, but too few testers have confirmed the mod there. Yellow: Palm asks before it installs. Red: something must be solved first."),
      },
    ],
  },
  {
    id: "runners",
    name: en("Runners"),
    icon: <Cpu size={19} aria-hidden />,
    list: [
      {
        id: "runner",
        q: en("What are runners?"),
        a: en("A runner is the program that runs GTA VI on your PC and loads your mods. Palm supports Shadder, LMB and Suspect. Each keeps its own mods, and Palm installs into the one in use."),
        go: [[en("Runners"), "runners"]],
      },
      {
        id: "works-on",
        q: en("How does Palm know which runners a mod works on?"),
        a: en("From PortWatch testers and from what the author writes, for each runner on its own. A tick means testers or the author confirmed it. A cross means they reported that it fails. A question mark means nobody has said, so Palm asks before it installs. A mod that can be installed is not a mod that is known to work."),
        go: [[en("Discover"), "discover"]],
      },
      {
        id: "vodka",
        q: en("What is Vodka?"),
        a: en("A runner that has been discontinued. Palm no longer officially maintains its support for it. Saves, backups and mods you already manage with Vodka stay in Palm. You can still use a copy you have, also offline, as a custom runner: under Runners, press Set up beside Custom folder and choose the folder that holds vodka.exe."),
        go: [[en("Runners"), "runners"]],
      },
      {
        id: "shadder",
        q: en("What is Shadder?"),
        a: en("One of the supported runners. Choose the engine program inside its engine folder, not Shadder.exe. Few authors say whether their mods run on it, so most show as unknown there."),
        go: [[en("Runners"), "runners"]],
      },
      {
        id: "lmb",
        q: en("What is LMB?"),
        a: en("Short for larp-more-better, another supported runner. Choose larp-launcher.exe. Palm installs into its bin folder and also shows mods in the mods folder beside the launcher. When a mod has its own build for LMB, Palm takes that one."),
        go: [[en("Runners"), "runners"]],
      },
      {
        id: "suspect",
        q: en("What is Suspect?"),
        a: en("Victory Suspect, another supported runner. Choose its launcher, VIctory-Suspect-Launcher.exe. Every version of Suspect has a folder of its own, and Palm follows its updates. Mods in the mods folder stay for every version. Mods for VISE lie in the version's folder, so Home offers to take them along after an update. VISE itself comes with Suspect. To use the newest VISE instead, press Let Palm manage it beside VISE in Settings, Foundations. Uninstall it there to go back."),
        go: [[en("Runners"), "runners"]],
      },
      {
        id: "custom",
        q: en("How do I use my own mod folder?"),
        a: en("Custom folder is for a runner Palm does not support."),
        steps: [
          en("Open Runners."),
          en("Press Set up beside Custom folder and choose the folder."),
          en("Press Use if it is not in use yet."),
        ],
        note: en("There, Palm only copies files, backs up what they replace and removes them again. It cannot start the game, read saves or check whether mods work. A folder that holds Vodka is the exception: there all of that still works."),
        go: [[en("Runners"), "runners"]],
      },
      {
        id: "specific",
        q: en("Why does a mod need a certain runner?"),
        a: en("Its author built or tested it for that one. Palm takes the file for your runner when there is one, and asks when a download holds several versions. Mods made for VIper do not work, because Palm does not support that loader."),
      },
      {
        id: "switch",
        q: en("How do I switch runners or take my mods along?"),
        a: en("Close the game, open Runners and press Use. To take mods along, open the runner's details there and press Copy mods. The mods in the old runner stay where they are."),
        go: [[en("Runners"), "runners"]],
      },
      {
        id: "loaders",
        q: en("What are VISE and ViceHook, and why are they not mods?"),
        a: en("They are loaders: programs that start mods inside the game. Many mods need one of them and do nothing without it. They stand at the top of Your mods with their version, menus, updates and the mods that need them. Turning one off first shows which mods stop working."),
        go: [[en("Loaders"), "installed", "loaders"]],
      },
      {
        id: "folders",
        q: en("Which folder is loaded by whom?"),
        a: en("mods\\*.dll is loaded by the runner: Shadder, Suspect or LMB, which reads the mods folder beside its launcher as well as the one in bin. mods\\*.asi is loaded by ViceHook when ViceHook.dll sits in mods, and otherwise by the runner. plugins\\*.asi is loaded by VISE. scripts\\*.luau is run by VISE, through its vise-luau.asi."),
      },
      {
        id: "twice",
        q: en("Why does the same file in two folders load twice?"),
        a: en("Each loader reads its own folder and does not know the other. A plugin in mods and in plugins is started once by the runner or ViceHook and once by VISE. Two copies running together usually crash the game or do everything twice. Files in your folders finds this and switches off the copy that does not belong there."),
        go: [[en("Files in your folders"), "installed", "folders"]],
      },
      {
        id: "both",
        q: en("Can VISE and ViceHook be installed together?"),
        a: en("Yes. VISE brings a small ViceHook bridge, so mods written for ViceHook load even without it. If the real ViceHook is in mods, VISE notices it when the game starts, leaves its bridge out and works with the real one. What does go wrong is the same plugin in two folders, or a file that lies where nothing loads it, such as a plugin in plugins without VISE. Files in your folders shows both, each with a button that fixes it."),
        note: en("Some mods, such as ExtendedShops, still warn in the game that the two clash. If none of your mods needs ViceHook, switch it off to stop that message."),
        go: [[en("Files in your folders"), "installed", "folders"], [en("Loaders"), "installed", "loaders"]],
      },
    ],
  },
  {
    id: "mods",
    name: en("Your mods"),
    icon: <Layers size={19} aria-hidden />,
    list: [
      {
        id: "enabled",
        q: en("What is the difference between installed and enabled?"),
        a: en("Installed means the mod's files are on your PC. Enabled means your runner will also load them the next time the game starts. A mod you switch off stays installed and does nothing until you switch it on again."),
        go: [[en("Your mods"), "installed", "all"]],
      },
      {
        id: "toggle",
        q: en("How do I turn a mod on or off?"),
        a: en("Close the game, then use the switch on the mod's tile in Your mods. It counts from the next time the game starts. To switch many at once, use a mod set."),
        note: en("Some mods have no switch. They are active while they are installed."),
        go: [[en("Your mods"), "installed", "all"], [en("Mod sets"), "installed", "sets"]],
      },
      {
        id: "active",
        q: en("How do I see which mods are active?"),
        a: en("Open the Enabled tab in Your mods. It lists only mods your runner will really load. One that is switched on but cannot load is under Disabled as Not loading, with the reason."),
        go: [[en("Enabled"), "installed", "enabled"]],
      },
      {
        id: "update",
        q: en("How do I update my mods?"),
        a: en("A number on Your mods means updates are waiting for the runner in use. Mods that are off are left out until you turn them on. Your settings and what is on or off stay as they are."),
        steps: [
          en("Close the game."),
          en("Open Your mods, Updates and press Check for updates."),
          en("Press Update on a mod, or Update all."),
        ],
        go: [[en("Updates"), "installed", "updates"]],
      },
      {
        id: "remove",
        q: en("How do I uninstall a mod?"),
        a: en("Palm removes the files it installed and puts back what they replaced. Files you changed yourself stay, unless you choose to remove them too."),
        steps: [
          en("Close the game."),
          en("Open the mod in Your mods."),
          en("Press Uninstall and confirm."),
        ],
        go: [[en("Your mods"), "installed", "all"]],
      },
      {
        id: "byhand",
        q: en("What does \"installed by hand\" mean, and what does Manage do?"),
        a: en("The file is in your runner's folders, but Palm did not put it there. Palm recognises many such files by their name and checks their contents against the releases it knows. Manage brings the mod under Palm's care: switch, backups, undo and, when the file matches a release, the version and its updates. Palm never takes a file over by itself."),
        go: [[en("Files in your folders"), "installed", "folders"]],
      },
      {
        id: "keep",
        q: en("What do \"changed or self-built\" and \"Keep this version\" mean?"),
        a: en("Changed or self-built means the file differs from every release Palm knows, for example a translation or your own build. Keep this version takes a mod out of Update all: a new version shows only as a hint. Palm turns it on by itself when it finds a mod's files changed, and asks before any update, because an update would put the files from the source in their place. Palm backs them up first, so Settings, Backups can undo it."),
        go: [[en("Backups"), "settings", "backups"]],
      },
      {
        id: "source",
        q: en("What is Change source for?"),
        a: en("Updates normally come from where the mod is listed. Change source, under Advanced in a mod's details, lets them come from another GitHub repository, for example a fork with a translation or a fix. The mod keeps its name, notes and settings."),
      },
      {
        id: "own",
        q: en("What is an own mod?"),
        a: en("A mod Palm did not get from a source and cannot recognise. One click makes such a file your own mod, with a name of your choice, a note, a switch, backups and undo. Several files can be merged into one own mod. Enter a GitHub repository under Change source and it gets updates too."),
        go: [[en("Files in your folders"), "installed", "folders"]],
      },
      {
        id: "lists",
        q: en("What is the difference between my lists and mod sets?"),
        a: en("A list remembers mods you are interested in, installed or not, for example to try later. Add a mod with the list button on its tile or page, and show one list in Discover. A list never changes your game. A mod set remembers which of your installed mods are on, and choosing it switches exactly those on and the rest off."),
        go: [[en("Mod sets"), "installed", "sets"]],
      },
    ],
  },
  {
    id: "trouble",
    name: en("Troubleshooting"),
    icon: <Wrench size={19} aria-hidden />,
    list: [
      {
        id: "nothing",
        q: en("A mod is installed, but nothing happens in the game. Why?"),
        a: en("Most often its loader is missing or off, or the game was already running. Mods load only when the game starts."),
        steps: [
          en("Restart the game."),
          en("Check that the mod is under Enabled in Your mods. If it says Not loading, open it to see why."),
          en("Check under Runners that the runner you play with is the one in use."),
          en("Look at the mod's page: some mods need a key press or a place in the game."),
        ],
        go: [[en("Your mods"), "installed", "all"], [en("Runners"), "runners"], [en("Loaders"), "installed", "loaders"]],
      },
      {
        id: "disabled",
        q: en("Why is a mod shown as disabled or not loading?"),
        a: en("Disabled means it is switched off. Not loading means it is on, but your runner will not load it. Open the mod to see the reason."),
        steps: [
          en("VISE is missing or off: get it or switch it on under Loaders."),
          en("Files are missing: install the mod again. Check Protection history too, in case Windows removed them."),
          en("Native mods are switched off: turn them on in your runner, or in LMB's launcher."),
          en("Wrong folder or a second copy: fix it under Files in your folders."),
        ],
        go: [[en("Loaders"), "installed", "loaders"], [en("Files in your folders"), "installed", "folders"]],
      },
      {
        id: "download",
        q: en("Why is a download failing?"),
        a: en("Usually the connection dropped, or the site limits how often it can be asked. The Downloads page shows the exact reason."),
        steps: [
          en("Open Downloads, read the reason and press Retry."),
          en("If it names a limit, wait the time shown, or sign in to GitHub."),
          en("If the file does not match its checksum again and again, tell the mod's author."),
        ],
        go: [[en("Downloads"), "downloads"], [en("Mod sources"), "settings", "sources"]],
      },
      {
        id: "limit",
        q: en("What does \"api.github.com limits how often it can be asked\" mean?"),
        a: en("Without a sign-in, GitHub answers 60 requests an hour, and Palm has used them up. Wait the minutes shown, or sign in to GitHub in Settings, Mod sources, which raises the limit to 5,000. A token without any permission is enough."),
        go: [[en("Mod sources"), "settings", "sources"]],
      },
      {
        id: "defender",
        q: en("Windows Security removed a mod. What now?"),
        a: en("Microsoft Defender found a threat in the file, so Palm stopped. It can be a false alarm, but Palm cannot tell. A window shows which file it was and helps you look into it."),
        steps: [
          en("Press Check on VirusTotal to see what other antivirus programs say about the file."),
          en("Only if you trust the author: press Open Protection history, find the file, and choose Actions, Allow on device. Back in Palm, the install tries again by itself."),
          en("Or press Allow through security? in that window. Palm then adds the file to the exclusions of Windows Security after a warning."),
          en("Ask the mod's author about it, and leave the mod out if you are unsure."),
        ],
        note: en("Allow a file only if you trust its author. It runs with full access to your PC."),
        go: [[en("Downloads"), "downloads"]],
      },
      {
        id: "nogame",
        q: en("Why can't Palm find my game or runner?"),
        a: en("It may be in an unusual folder, or it was moved."),
        steps: [
          en("For the runner, press Set up or Change under Runners and choose its program: Shadder's engine program, larp-launcher.exe, or Suspect's launcher."),
          en("For the game, press Change beside Game folder in Settings, Folders and choose the folder with the game's program."),
          en("If a runner has moved, Home offers Take the mods along."),
        ],
        go: [[en("Runners"), "runners"], [en("Folders"), "settings", "folders"]],
      },
      {
        id: "fails",
        q: en("What should I do if a mod fails to install?"),
        a: en("Read the message first, it names the cause. When an install fails halfway, Palm puts every file back."),
        steps: [
          en("Close the game. Palm changes no mods while it runs."),
          en("Install what the mod needs, such as VISE or another mod, when Palm offers it."),
          en("For a damaged archive, download the mod again."),
          en("If it still fails, press Ask an AI on the message, or report the problem."),
        ],
        note: en("If Palm says that putting files back failed, close the game and restart Palm. It then tries again."),
        go: [[en("Downloads"), "downloads"], [en("About Palm"), "settings", "about"]],
      },
      {
        id: "grey",
        q: en("Why are the buttons for my mods greyed out?"),
        a: en("The game is running. Its files are in use, so Palm changes nothing until you close it. If the game is closed and Palm still says it is running, look for the runner in Windows Task Manager."),
      },
      {
        id: "crash",
        q: en("The game crashes with mods. How do I find the cause?"),
        a: en("After a crash on Vodka, Home may name a mod from the crash report. That is a hint, not proof. To be sure, test with your mods off."),
        steps: [
          en("Under Mod sets, press Turn all mods off and start the game."),
          en("If it runs, close it, press Turn mods back on, and switch half of your mods off."),
          en("Repeat with the half that crashes until one mod is left."),
          en("Update that mod, or leave it off and tell its author."),
        ],
        note: en("If it also crashes with all mods off, the cause is probably not a mod."),
        go: [[en("Mod sets"), "installed", "sets"]],
      },
      {
        id: "compat",
        q: en("How do I solve common compatibility problems?"),
        a: en("Sort Your mods by Problems first and open each mod with a warning sign. It says what is wrong and offers a button where Palm can fix it."),
        steps: [
          en("Loader too old or missing: update or get it under Loaders."),
          en("Game version changed: update the mod, or press It still works if it runs fine."),
          en("Two mods on one key: change one under Key bindings."),
        ],
        go: [[en("Problems first"), "installed", "attention"], [en("Loaders"), "installed", "loaders"], [en("Key bindings"), "keys"]],
      },
    ],
  },
  {
    id: "general",
    name: en("General"),
    icon: <Info size={19} aria-hidden />,
    list: [
      {
        id: "settings",
        q: en("How do I change Palm's settings?"),
        a: en("Open Settings at the bottom left. Changes are saved at once. Language, colours and layout are under Look and sound. Ctrl K finds any setting by name."),
        go: [[en("Look and sound"), "settings", "look"]],
      },
      {
        id: "undo",
        q: en("How do I undo something Palm changed?"),
        a: en("Close the game, open Settings, Backups and press Undo beside the change. What is there now is backed up first."),
        go: [[en("Backups"), "settings", "backups"]],
      },
      {
        id: "saves",
        q: en("Does Palm back up my saved games?"),
        a: en("Yes, before mods change. Palm keeps the last 20 of these copies and every one you make yourself. Restore one under Game saves, with the game closed."),
        go: [[en("Game saves"), "settings", "saves"]],
      },
      {
        id: "palmupdate",
        q: en("How do I check for Palm updates?"),
        a: en("Palm checks when it starts and updates itself if Update Palm automatically is on. To check by hand, press Check now in Settings, About Palm. Release notes, at the bottom left, shows what changed."),
        go: [[en("About Palm"), "settings", "about"]],
      },
      {
        id: "log",
        q: en("Where can I find the log?"),
        a: en("In Settings, About Palm. View log shows it, and Data folder opens the folder with palm.log. It says what Palm did and why a download failed."),
        go: [[en("About Palm"), "settings", "about"]],
      },
      {
        id: "bug",
        q: en("How do I report a bug or get help?"),
        a: en("If only one mod misbehaves, ask its author through the mod's page. If Palm itself does something wrong, press Report a problem at the top of this page."),
        steps: [
          en("Write what went wrong and choose what it is about."),
          en("Look through what Palm adds, such as its log and your list of mods. Untick what you do not want to send."),
          en("Press Send report. If this Palm cannot send reports yet, save the report as a file and add it to an issue on GitHub."),
        ],
        note: en("Only Palm's developer can read a sent report. An issue on GitHub is public. Passwords, keys and your user name are taken out, but read the text yourself first."),
        go: [[en("About Palm"), "settings", "about"]],
      },
    ],
  },
];

// Kept while the app runs, so coming back from a linked page shows the answer again.
const kept = { cat: "", open: [] as string[] };

/** The Help Center: questions by topic, with search. Opened with the FAQ button. */
export function Faq() {
  const s = useStore();
  const [cat, setCat] = useState(kept.cat);
  const [open, setOpen] = useState(kept.open);
  const [q, setQ] = useState("");
  [kept.cat, kept.open] = [cat, open];
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const hit = (e: Entry) => {
    const text = [e.q, e.a, ...(e.steps ?? []), e.note ?? ""].map((x) => t(x)).join(" ").toLowerCase();
    return words.every((w) => text.includes(w));
  };
  const found = HELP.map((c) => ({ ...c, list: c.list.filter(hit) }));
  const count = found.reduce((n, c) => n + c.list.length, 0);
  const shown = found.filter((c) => c.list.length && (!cat || c.id === cat));
  const flip = (id: string) => setOpen(open.includes(id) ? open.filter((x) => x !== id) : [...open, id]);
  const all = () => {
    setQ("");
    setCat("");
  };
  return (
    <div className="help">
      <Head title={t("Help Center")} text={t("Find answers and fix common problems.")}>
        <Button icon={<Bug size={15} />} onClick={() => s.report()}>
          {t("Report a problem")}
        </Button>
        {open.length > 0 && (
          <Button kind="quiet" icon={<ChevronsDownUp size={15} />} onClick={() => setOpen([])}>
            {t("Collapse all")}
          </Button>
        )}
      </Head>
      <label className="search">
        <Search size={18} aria-hidden />
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Search questions and answers")} aria-label={t("Search questions and answers")} />
        {q && (
          <button type="button" className="icon" aria-label={t("Clear search")} onClick={() => setQ("")}>
            <X size={16} />
          </button>
        )}
      </label>
      <Tabs label={t("Topic")} value={cat} onChange={setCat} items={[["", t("All"), count], ...found.map((c) => [c.id, t(c.name), c.list.length] as [string, string, number])]} />
      <p className="sr-only" role="status">
        {words.length > 0 && tn(shown.reduce((n, c) => n + c.list.length, 0), "1 question found", "{n} questions found")}
      </p>
      <div className="page-swap" key={cat}>
        {shown.map((c) => (
          <section key={c.id} className="panel">
            <h2>
              {c.icon} {t(c.name)}
            </h2>
            {c.list.map((e) => (
              <details key={e.id} open={open.includes(e.id)}>
                <summary
                  onClick={(ev) => {
                    ev.preventDefault();
                    flip(e.id);
                  }}
                >
                  {t(e.q)}
                  <ChevronDown size={18} aria-hidden />
                </summary>
                <div className="answer">
                  <p>{t(e.a)}</p>
                  {e.steps && (
                    <ol>
                      {e.steps.map((x) => (
                        <li key={x}>{t(x)}</li>
                      ))}
                    </ol>
                  )}
                  {e.note && (
                    <p className="hint">
                      <TriangleAlert size={16} aria-hidden /> <span>{t(e.note)}</span>
                    </p>
                  )}
                  {e.go && (
                    <div className="row">
                      {e.go.map(([name, page, view]) => (
                        <Button key={name} onClick={() => s.go(page, view)}>
                          {t("Open {name}", { name: t(name) })}
                        </Button>
                      ))}
                    </div>
                  )}
                </div>
              </details>
            ))}
          </section>
        ))}
        {!shown.length && (
          <Empty title={t("No answer found")} text={count ? t("Other topics have matches.") : t("Try fewer or other words. You can also report the problem with the button at the top.")}>
            <Button onClick={count ? () => setCat("") : all}>{count ? t("Search all topics") : t("Show all questions")}</Button>
          </Empty>
        )}
      </div>
    </div>
  );
}
