<a name="top"></a>

<p align="center">
  <img src="docs/readme/banner.svg" alt="Palm, the mod manager for GTA VI: a palm beach skyline at sunset" width="100%">
</p>

<h3 align="center">Find mods, check them against your setup, install them with one click<br>and keep them up to date.</h3>

<p align="center">
  <a href="https://github.com/signup098ezxs/Palm/releases/latest/download/Palm-setup.exe"><img src="docs/readme/download.svg" alt="Download Palm for Windows" width="340"></a>
</p>

<p align="center">
  <a href="https://github.com/signup098ezxs/Palm/releases/latest"><img src="https://img.shields.io/github/v/release/signup098ezxs/Palm?style=for-the-badge&label=release&color=ff4f97&labelColor=1d0f2c" alt="Latest release"></a>
  <a href="https://github.com/signup098ezxs/Palm/releases"><img src="https://img.shields.io/github/downloads/signup098ezxs/Palm/total?style=for-the-badge&color=ff9a5c&labelColor=1d0f2c" alt="Downloads"></a>
  <a href="https://github.com/signup098ezxs/Palm/stargazers"><img src="https://img.shields.io/github/stars/signup098ezxs/Palm?style=for-the-badge&color=ffd23f&labelColor=1d0f2c" alt="Stars"></a>
  <a href="https://github.com/signup098ezxs/Palm/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/signup098ezxs/Palm/release.yml?branch=main&style=for-the-badge&label=build&labelColor=1d0f2c" alt="Build status"></a>
  <br>
  <img src="https://img.shields.io/badge/runs%20with-Shadder%20%7C%20LMB%20%7C%20Suspect%20%7C%20Vodka%20Continued%20%7C%20Tequila-ab84ff?style=for-the-badge&labelColor=1d0f2c" alt="Runs with Shadder, LMB, Suspect, Vodka Continued and Tequila">
</p>

<p align="center"><b>
  <a href="#install">Install</a> ·
  <a href="#take-a-look">Screenshots</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="#where-mods-come-from">Sources</a> ·
  <a href="#thanks">Thanks</a> ·
  <a href="#for-developers">Developers</a> ·
  <a href="#report-a-problem">Report a problem</a>
</b></p>

<p align="center">
  <img src="docs/readme/showcase.webp" alt="Three Palm windows: Discover with GTA VI mods to install, Your mods and the Help Center" width="100%">
</p>

**The best mod manager for GTA VI right now**, with the most thorough compatibility checker, fast one-click updates, and full support for **Shadder**, **larp-more-better (LMB)**, **Suspect**, **Vodka Continued** and **Tequila**.

> **Palm supports [Vodka Continued](https://git.gtahub.st/ClemEsBot1/vodka-continued)**, which carries on from the original Vodka. The original has been discontinued, and Palm no longer officially maintains its support for it. Its saves, backups and mods stay in Palm, and a copy you still have works as a custom runner: under **Runners**, press **Set up** beside **Custom folder** and choose the folder that holds `vodka.exe`.

<p align="center">
  <img src="docs/readme/features.svg" alt="One-click installs. Checked first: conflicts, missing loaders and shared keys. Fast updates that keep your settings. Five runners: Shadder, LMB, Suspect, Vodka Continued and Tequila. Backup and undo. Keys and mod sets." width="100%">
</p>

<details>
<summary><b>More about these</b></summary>
<br>

- **Best compatibility checker:** before anything is installed, Palm checks the mod against your setup: files another mod already uses, the same mod loading twice, missing VISE or ViceHook, the game and loader versions the author names, shared hotkeys, mods that rival each other, and old helper programs left behind. Every point says how Palm knows it, and "nothing found" never turns into "works" without tester reports.
- **Fast updating:** Palm checks your mods for updates when it starts. One click updates one mod or all of them, keeps your edited settings and on/off state, and can be undone. Palm updates itself too, and shows what changed.
- **Shadder, LMB, Suspect, Vodka Continued and Tequila:** set up all of them, switch with one click, and see which one Palm is managing at the top. Each runner keeps its own mods, and "Copy mods to" another runner takes your whole setup across with a preview, backups and undo.
- **Safe by design:** every change is backed up and journaled, so a crash or power cut never leaves a half-installed mod. Microsoft Defender checks every download first, and Palm says what it found out about each program without calling an unknown one malware or an unflagged one safe.

</details>

## Install

> [!IMPORTANT]
> Palm doesn't include or download GTA VI. Supply your own game files, then set your folders so Palm knows where to install mods.

1. Download [`Palm-setup.exe`](https://github.com/signup098ezxs/Palm/releases/latest) and run it. It installs for your Windows account only.
2. Press **Find my folders** on the first screen, or pick your runner and game folder yourself.
3. Open **Discover**, choose a mod and press **Install**.

> [!NOTE]
> Windows may show "Windows protected your PC", because the file has no paid publisher certificate. This is a warning about an unknown publisher, not a virus found. Palm needs Microsoft's WebView2, which Windows 11 includes.

<details>
<summary><b>Which folders Palm needs</b></summary>
<br>

- **Runner:** Shadder's `engine\shadder-v11-engine.exe`, `larp-launcher.exe` of [larp-more-better](https://github.com/larp-more-better/larp-more-better) (LMB), Suspect's launcher `Suspect-Launcher.exe` (its Classic and Native engines, and Victory Suspect up to 2.4), `vodka-continued-launcher.exe` of [Vodka Continued](https://git.gtahub.st/ClemEsBot1/vodka-continued), or `tequila-launcher.exe` of [Tequila](https://github.com/recompdev/tequila), whose Classic and Native engines use the same mods. Mods are installed beside the runner. You can set up several and switch between them at the bottom left; each has its own list of mods.
- **Game folder:** tells Palm your game version. Palm changes it only when you agree to let a mod replace the game's own files.

"Find my folders" on the first screen looks for both. You can also pick them yourself and change them in Settings.

</details>

<details>
<summary><b>How Palm updates itself</b></summary>
<br>

After an update, Palm shows what changed in a window you close with the X. "Release notes" at the bottom left shows them again, with earlier versions.

Palm updates itself when it starts. Every update is checked against Palm's signing key before it is installed. You can turn this off in Settings. A Palm that is two or more releases behind shows only its update screen until it is updated, also with this setting off. Your mods keep working in the game, and without a connection Palm opens as usual.

</details>

<p align="center">
  <img src="docs/readme/divider.svg" alt="Palm logo" width="100%">
</p>

## Take a look

<table>
  <tr>
    <td width="50%" align="center"><img src="docs/readme/home.webp" alt="Home, with the runner, updates and quick settings" width="100%"><br><b>Home</b><br><sub>Your runner, your updates and Play in one place</sub></td>
    <td width="50%" align="center"><img src="docs/readme/discover.webp" alt="Discover, with mods as tiles" width="100%"><br><b>Discover</b><br><sub>GTA VI mods from several sources, one click to install</sub></td>
  </tr>
  <tr>
    <td width="50%" align="center"><img src="docs/readme/mods.webp" alt="Your mods, with VISE on top and a tile per mod" width="100%"><br><b>Your mods</b><br><sub>Versions, updates, problems and switches at a glance</sub></td>
    <td width="50%" align="center"><img src="docs/readme/keys.webp" alt="Key bindings, listing which mod uses which key" width="100%"><br><b>Key bindings</b><br><sub>Which mod uses which key, and which keys clash</sub></td>
  </tr>
</table>

## What it does

| Page | What you can do |
| --- | --- |
| Home | Start the game, switch mod sets, see updates, new mods and anything that needs attention |
| Discover | Browse by type and source, search, filter and sort GTA VI mods, save favourites, keep your own lists, and install one with a click. Each tile shows its source and, where the source gives them, stars, likes and downloads. Mods of the week shows up to five well-liked mods that are confirmed to work |
| Modpacks | Collections of mods that users share. Search them, see their runner, how demanding they are and what changed in each version, check every mod for programs (.exe) first, and install or update the whole collection. Publish your own and keep it up to date |
| Your mods (`Ctrl I`) | VISE and ViceHook on top, with their menus and switches, then every mod as a tile or in a list, with the tabs All mods, Enabled, Disabled and Updates, a search, a type filter and sorting. A tile shows the installed version, a waiting update and possible problems, and links to the mod's page and settings. Click it for everything else. The list also shows mod sets and files put there by hand. Tools holds mod sets, loaders, files put there by hand, and sharing or copying your list |
| Key bindings | Which mod uses which key, keys two mods share, changing a key in place, and switching single keys or controller buttons off |
| Downloads | Progress, pause, resume, cancel, retry, one by one or all at once |
| Runners | Switch between the supported runners, Shadder, LMB, Suspect, Vodka Continued and Tequila, set each one up, open its program, mods and saves folders, copy mods across. A **Custom folder** installs into any folder you choose; Palm only copies, backs up and removes files there, and cannot start the game, read saves or say whether mods work. A folder that holds Vodka is the exception: there all of that still works |
| Settings | Folders, sources, launcher, colours, sounds, game save copies, backups and undo, and the log |
| FAQ (under Play) | The Help Center: answers and step-by-step fixes by topic, with a search and buttons that open the page an answer talks about |

<details>
<summary><b>Installing and playing</b></summary>
<br>

**Install** downloads the best file for your runner, verifies it, checks it against your setup and puts the files in place. Palm asks you something only when there is a real conflict, a missing dependency such as VISE, several versions to choose from, a second mod menu, a security question, or a mod its author shares in a way that must be done by hand. Things Palm is merely unsure about are kept as notes and never stop an install.

**Play** starts the game when Palm can ask your runner's own launcher to do so. With any other launcher, Palm only opens it and you press play there.

**Mods that must be downloaded by hand:** after you open the mod's page from Palm, it watches your Downloads folder while that window is open. It installs the file by itself when the file clearly belongs to that mod, and otherwise asks first.

**Share a mod list** as plain text with names, versions and links. Someone else pastes it into their Palm, which installs the newest version of each listed mod that is in Discover, with the usual checks.

**Shortcuts:** drop a mod file anywhere on Palm to install it. `Ctrl K` searches mods, pages and settings, `Ctrl F` searches the page, `Ctrl 1` to `Ctrl 5` switch pages, `Ctrl I` opens your mods, `Alt Left` goes back from a mod, and `Left` and `Right` step to the previous or next mod of the list you opened it from, as filtered and sorted there.

**After a crash**, Home names the installed mods that appear in the runner's crash report. That is a hint, not proof. It also lists the mods that are new, updated or switched on since the game last ran without a crash, and one button undoes those changes. "Find the mod" searches for the cause with you, try by try.

</details>

<details>
<summary><b>Your mods, sets and lists</b></summary>
<br>

**Enabled means loaded:** a mod counts as enabled only while your runner will load it: its files are switched on, in a folder the runner reads, and its loader is on. One that is switched on but cannot load is under Disabled as "Not loading", with the reason.

**Mod sets** remember which mods are on, so you can switch between groups. "Turn all mods off" is the quick way to see whether a mod causes a problem. It switches VISE off too. Files that have no on/off switch stay as they are.

**Your lists:** put any mod on lists of your own, such as "Try later", with the list button on its tile or page, and show one list in Discover. Lists only remember mods; mod sets switch your installed mods on and off.

**Installed by hand:** Palm recognises mod files it finds but did not put there, by file name, confirmed by checksum. Such a file shows as "Leonida-Map-Tracker, installed by hand" with a button "Manage". When the checksum matches a release, Palm knows the version and offers updates once it manages the mod; when it does not, the mod reads "changed or self-built" and is kept at its version. Without a matching checksum, Palm shows the version the file states next to its own name, when it states exactly one. Palm ships the names of known files and learns the names of every mod it installs. It never takes a file over by itself.

**Own mods:** a file Palm cannot recognise becomes your own mod with one click: a name of your choice, a note, an on/off switch, backups and undo, and updates from a GitHub repository once you enter one under "Change source". Several own mods can be merged into one. Files Palm does not manage yet are under Your mods > Tools > Files in your folders, where one click resolves each.

**Other languages:** Palm speaks English, German and Chinese, and follows Windows unless you choose one in Settings. Translate with Google on a mod's page opens that page translated in your browser. To translate the pages Palm opens for a download, switch on **Open mod pages in my browser** in Settings, Mod sources.

**Keep this version** takes a mod out of "Update all". A new version then shows only as a hint, and updating asks first. Palm turns it on by itself when a mod's files changed since install, such as a translation or your own build, so an update never replaces them unasked. **Change source** lets updates come from another GitHub repository, for example a fork.

**Choose parts** installs a mod without some of its texture or model folders, for example Real Brands VI without the car badges. It is under Advanced in a mod's details, and in the window where Palm asks before an install. Palm remembers the choice and applies it to every update. New folders in an update are installed, and Palm tells you. Code and scripts always stay.

</details>

<details>
<summary><b>Loaders, folders and runners</b></summary>
<br>

**Loaders:** VISE and ViceHook are the loaders other mods run on. They stand at the top of Your mods with their version, updates and the mods that need them, whether Palm installed them or you did. Turning one off first names the mods that stop working, and installing a mod that needs one offers to bring it along. Suspect up to 2.4 comes with its own VISE. "Let Palm manage it" puts the author's VISE in its place, and Palm then updates, switches and undoes it as with the other runners. It turns off the menu switch in Suspect's launcher so that the two do not get in each other's way, and uninstalling VISE brings Suspect's own back. Palm also checks this setup and names what is wrong.

**One place per file:** which loader picks up a file depends on its folder. `mods\*.dll` is loaded by the runner, `mods\*.asi` by ViceHook when it sits there and otherwise by the runner, `plugins\*.asi` and `scripts\*.luau` by VISE. Palm checks these folders all the time and names two problems, each with one button: a file that loads twice because it is in mods and in plugins (turn one copy off), and a file that lies where nothing loads it (move it, or get VISE). VISE and ViceHook run side by side: VISE leaves its own ViceHook bridge out when ViceHook is there.

**LMB** (larp-more-better) has its engine beside its launcher since 0.9, and in `bin` before that. Each engine loads only what lies beside it, plus the `mods` folder beside the launcher. Palm installs beside the engine the launcher starts, follows when that changes, and offers to copy mods over that lie beside the other one. It shows, switches and updates mods in every folder LMB reads. A mod switched off in Palm is off in LMB's launcher too, and the other way round. Palm reads `lmb.toml` for your game folder, saves, keys and Clean Session, and never writes to it. When a mod has its own build for LMB or larp, Palm takes that one.

**Copy to Shadder** (or to another runner) under Your mods > Tools copies the mods Palm tracks in one runner into another. Choose From and To, tick the mods and copy. Each mod is marked as new, an update or a replacement; mods already there are left out, and mods that cannot be copied say why. "Which files change" lists every file. Replaced files are backed up, settings already in the other runner stay, and parts that are off stay off. "Undo the copy" puts everything back. Saves, logs and runner-only folders such as `shader-replace` and Shadder's `mods-optional` are never copied.

**Saves** (Runners > Saves, or Settings > Game saves) copies the saves of one runner to another and holds your save backups. Palm warns when the save may need mods the other runner does not have, and backs up the saves it replaces.

</details>

<details>
<summary><b>What the colours mean</b></summary>
<br>

- **Green, "Works for testers, no known conflicts":** nothing Palm can check is wrong, and PortWatch testers got it running on the runner you use.
- **Grey, "No conflicts found, but not proven by testers":** nothing Palm can check is wrong, but too few people have reported that it works.
- **Yellow, "Potential issues":** Palm stops and asks before installing.
- **Red, with the problem's name, such as "Needs VISE":** Palm will not install until it is solved. Only a missing dependency can be skipped, with "Install without it".

Each point shows how Palm knows: checked on your PC, stated by the author, reported by testers, or no information. The versions of testers and authors may differ from yours.

Every mod also shows a mark for each runner, Shadder, LMB, Suspect, Vodka Continued and Tequila, each from its own evidence:

- **Tick, supported:** at least three PortWatch testers with three in four successes, or the author says it works there.
- **Cross, not supported:** testers or the author report that it does not work there.
- **Question mark, unknown:** nobody has said, or too few have. Palm asks once before it installs such a mod on that runner.

Palm never takes one runner's result for another, and never calls a mod supported because its files can be installed.

</details>

<details>
<summary><b>How installs stay safe</b></summary>
<br>

- Archives (ZIP, RAR, 7Z) are unpacked to a temporary folder first. Unsafe paths, links and oversized archives are refused.
- Files in a mod are never run. Programs, scripts and stand-in system libraries such as `xinput1_4.dll` are left out, and listed. VISE is the exception: its loader is installed from VISE's own release, after its checksums are verified.
- Every file that will be replaced or removed is copied first. A journal is written before any change, so an install cut off by a crash is undone at the next start.
- Uninstall removes only files Palm installed and you have not changed. Settings > Backups can undo any change.
- Your game saves and settings are backed up before mods change. Each backup lists its saved games, and saves and settings are restored separately. Palm keeps the last 20 of these backups, and every one you make yourself. Restore one in Settings > Game saves.
- Palm does not install or remove mods while the runner is running.

</details>

<details>
<summary><b>Ask an AI</b></summary>
<br>

When an install runs into a problem, "Ask an AI" prepares a request with what you tried, the mod, the check's findings, your runner, game version, installed mods and the last log lines, for you to copy into any assistant. Palm sends it nowhere.

</details>

<a id="report-a-problem"></a>
<details>
<summary><b>Report a problem</b></summary>
<br>

"Report a problem" is in the Help Center, in Settings > About Palm, in the search, and on messages about failed installs, failed downloads and crashes. You write what went wrong, and Palm adds its log, the errors it noted, your runners, your mods and their versions, and your settings and folders.

- You see every file of the report before it is sent and can leave files out. Palm only tries again to send a report you already sent when there was no connection.
- Passwords, keys, cookies, sign-ins, email addresses and user names are removed where Palm recognises them. It looks for patterns, so read the report yourself too. Your files, saves, lists and notes are never part of it.
- Palm asks once whether it may send a report by itself when the game or Palm crashes. Without your yes it never does. You can change your answer in Settings > About Palm. These reports hold the same files, are cleaned the same way, and are deleted after about 30 days.
- A sent report can be read by Palm's developer only. You can also save the report as a file instead of sending it.

**Suggest a feature**, the light bulb in the side bar, sends an idea to the same place. Only your text and the versions of Palm, Windows and your runner go with it.

**Inbox**, in the side bar once you have sent something, shows your reports and ideas with the answers to them. You can write back, and both sides see whether a message was read. Palm asks for answers when it starts and every ten minutes, and sends only the random keys it made for your own reports. Your messages are cleaned the same way as a report.

How the inbox works and how to set one up is in [reports/README.md](reports/README.md).

**Modpacks** asks Palm's modpack server for the list when you open the page. When you publish, only the list of mods, your texts and the creator name you choose are sent, never mod files. When Palm starts, it asks the same server how many stars the mods have. While it is open, it stays connected to that server, which counts these connections for the number of active people beside its name. Nothing about you or your mods is sent for that, and nothing is kept once Palm closes. When you star a mod or a modpack, Palm sends which one, with a random key made on your PC, so each person counts once. How the server works is in [modpacks/README.md](modpacks/README.md).

</details>

<details>
<summary><b>Limits</b></summary>
<br>

- Runners and launchers are not listed, because they are not mods. VIper mods are not supported: they are only released through VIper's own launcher.
- Mods that unlock GTA+ are refused.
- A mod that only works with its own installer, because that rebuilds the game's files, is refused with a message. Its page says how to install it.
- A mod that replaces the game's own `.rpf` archives is installed only after you agree. Palm copies the originals first and puts them back on uninstall. It replaces only archives your game already has, and needs free space for the copies. If a game update changed an archive meanwhile, Palm leaves the newer file alone.
- Many mods don't state a game or loader version. Palm says so instead of guessing.
- Programs (`.exe` files) that come with mods are blocked, the mods are not. Setup programs are left out without a question, as Palm does their work. For any other program Palm shows what it is for, who signed it, what it is able to do and whether the mod seems to need it, and asks whether to install the mod with or without it. A mod that is only a program needs your yes. The block stays on for all others, and you can turn it off in Settings. Palm then installs, updates and removes such programs together with their mod. A mod that is only a program gets a folder of its own, `programs`, beside the runner. Palm never starts these programs, but a mod may start its own.
- PortWatch has few test results for LMB, Vodka Continued and Tequila and none for Shadder, so many mods show as unknown there. What authors write is read by simple rules: an unclear sentence counts as nothing said. Shadder's crash reports are not read yet.
- Keys set in LMB's launcher are shown but can only be changed there.
- Palm compares hotkeys only when mods name them in a settings file. Keys fixed inside a mod's code, and two mods changing the same thing while the game runs, cannot be seen beforehand.
- After your game changes version, Palm marks mods last used with the old one until you update them or confirm they still work.
- Warnings read from a mod's description can be wrong, so wording alone never blocks an install.
- GitHub allows 60 anonymous requests an hour. After that, Palm shows stored data, or finds a mod's newest full release on GitHub's website. If neither helps, it says when it can ask again. Signing in to GitHub raises the limit to 5,000.
- Palm asks Microsoft Defender to check every download before opening it, and refuses what Defender flags. When it flags one, Palm has Windows fetch its newest definitions and checks again, then says whether the file is known malware, an automatic detection or potentially unwanted software. Only for the last two can you allow that file: Palm adds it to the exclusions of Windows Security, after a warning and Windows' own permission prompt, and still has other versions of it scanned. A file with a sign of malware that no mod has a reason for, such as commands that switch off Windows Security, is not installed. Programs keep the mark of a download, so SmartScreen checks them when they are started. A clean result is no proof of safety. Mods run as programs with your account's access, so install only from authors you trust.

</details>

## Where mods come from

| Source | How |
| --- | --- |
| [PortWatch](https://portwatch-vi.xyz/mods/) | Its public catalogue file, read at most every 2 hours. Files come from each mod's own GitHub, Codeberg, CodeFloe or GitLab releases. |
| GitHub | Repositories tagged as GTA VI mods, read at most every 6 hours. Not reviewed by anyone, and labelled so. |
| Your own links | Any public GitHub repository with releases |
| [GTA6-Mods.io](https://gta6-mods.io/mods) | Its public mod pages, which its robots.txt and terms allow. Downloads come from the mod's own GitHub repository when its page names one. The site's own files are for people only: Palm opens the page in a window, you press Download there, and Palm installs the file. |
| [aVIary](https://aviary.at/mods/) | Off until you turn it on in Settings > Sources. Its public registry file on GitHub, read at most every 6 hours. Files come from each mod's own repository and are checked against the SHA-256 in the registry where the registry names them. Palm uses the list only when it carries aVIary's signature. While it is on, Palm also tells you which other mods a mod needs, which ones it clashes with, and keeps the files you changed that the list names |
| [GTAHub](https://git.gtahub.st/) | Off until you turn it on in Settings > Sources. The site's public API, for a few projects picked by hand (Keywright). Others can be added by link. Its files come from lucia.st, which some internet providers block. |
| [LibertyCity](https://libertycity.net/files/gta-6/) and [ViceMods](https://vicemods.net/mods) | Off until you turn them on in Settings > Sources. Their GTA VI mod lists, read whole at first and every two weeks, otherwise only the newest pages. LibertyCity asks programs not to read its whole list, and the setting says so. A mod that another source lists too is shown from there. Downloads work as for GTA6-Mods.io. |
| [GTA6-Mods.fr](https://gta6-mods.fr/en/) | Off until you turn it on in Settings > Sources. Its public mod list, read at most every 6 hours, which its robots.txt allows. A mod that another source lists too is shown from there. Downloads work as for GTA6-Mods.io. |

A listing appears in Discover only after Palm has established two things: that it is for GTA VI, and that it has a file Palm can install. Proof is the listing naming GTA VI, the project's README naming it, or a tester running it in GTA VI. Sites and mods for older GTA games are not accepted.

Preview pictures are the ones the author published, from the listing or the project's README. Mods without one say so.

Listings and pictures are stored, so Palm still shows them offline.

<details>
<summary><b>GitHub sign-in (optional)</b></summary>
<br>

Optional. GitHub answers 60 anonymous requests an hour; signed in, 5,000. In Settings > Mod sources, paste a [personal access token](https://github.com/settings/personal-access-tokens/new). A token without any permission is enough, because Palm only reads public data. Palm checks the token with GitHub and shows the account it belongs to.

The token is kept in the Windows Credential Manager, never in Palm's settings, log or diagnostics, and is sent to `api.github.com` only. If GitHub stops accepting it, Palm signs out by itself and says so.

</details>

<details>
<summary><b>AI agents (optional, off by default)</b></summary>
<br>

An AI assistant that supports the [Model Context Protocol](https://modelcontextprotocol.io) can work with Palm, once you turn on "Let AI agents connect" in Settings > AI agents. Until then it can neither read nor change anything. That page then shows the command to connect it, `"<path to palm.exe>" --mcp`, and a ready entry for the assistant's MCP settings, each with a copy button. Palm then runs without a window and talks to the assistant only.

- A connected agent can read: Palm's status, the runner and game version, the mod list in Discover, a mod's versions and description, the check Palm shows before an install, your installed mods, available updates, and the last install problems with the end of the log.
- It can install, update, switch and uninstall mods only after you also turn on "AI agents may change mods". That switch is off by default too.
- What an agent reads goes to the company that runs it. Your Windows user name is left out of folder paths.
- Its changes take the same path as your clicks: the same checks, Defender scan, backups and undo. It cannot install past a conflict or a mod that unlocks GTA+, and nothing changes while the game runs. A mod whose site lets only people download it needs you to download the file; the agent then installs that file.
- The window and an agent never change mods at the same moment: the second one is told "Palm is busy changing mods" and can try again a moment later.

Scripts get the same tools with JSON output: `palm.exe --json` lists them, `palm.exe --json search_mods query=trainer` runs one.

</details>

### Add an "Install with Palm" button to your mod

```markdown
[![Install with Palm](https://raw.githubusercontent.com/signup098ezxs/Palm/main/docs/open/badge.svg)](https://signup098ezxs.github.io/Palm/open/?mod=github:YOUR-NAME/YOUR-REPO)
```

Put this in your README with your own GitHub name and repository. It opens your mod's page in Palm. It never installs anything by itself, and it works for mods that Palm lists. On your own website you can link straight to `palm://mod/github:YOUR-NAME/YOUR-REPO`.

## Thanks

A big thank you to **Stefan Knaak ([@corgan2222](https://github.com/corgan2222))**. A large part of Palm since 0.8.0 comes from [his fork](https://github.com/corgan2222/Palm) and the pull requests he sent from it:

- VISE and ViceHook as foundations at the top of your mods, with their versions, updates, menus and keys, and installing them from the first setup or from Settings
- Recognising mods installed by hand, own mods, and the standing check that every file lies in the one place that loads it
- Keep this version, and choosing where a mod's updates come from
- Your own lists of mods, and the source picker and counts in Discover
- The German interface, and GTA6-Mods.fr as a source
- The optional GitHub sign-in, Ask an AI, and the questions and answers in Settings
- Many fixes, above all to how VISE and ViceHook are installed, updated and repaired

And since 0.9.0: changing a mod's settings and keys in Palm, new views in Discover, and taking your mods along when a runner's folder moves.

## For developers

Rust and Tauri 2 do all file work. React and TypeScript draw the interface.

<details>
<summary><b>Code layout, building and releasing</b></summary>
<br>

```
src-tauri/src/
  app.rs         commands, settings, start-up, log
  agent.rs       palm --mcp and --json, for AI agents and scripts
  signin.rs      optional GitHub sign-in, token in the Credential Manager
  detect.rs      finds the runners and the game
  runner.rs      reads a runner's folder; on/off switches
  transfer.rs    copies tracked mods from one runner to the other
  sources/       one file per source; forge.rs reads releases
                 and facts.rs decides which listings are proven
  net.rs         cached, rate-limited requests
  defender.rs    asks Windows Security about each download
  assess.rs      what Palm itself can tell about the files of a download
  downloads.rs   queue, pause, resume, checksums
  archive.rs     safe unpacking
  plan.rs        decides which file goes where
  compat.rs      builds the report
  keys.rs        reads hotkeys from settings files
  policy.rs      what Palm declines to list or install
  modpacks.rs    community modpacks: publish, compare, look for programs
  library.rs     install, update, uninstall, switch, undo, records
  foundation.rs  VISE and ViceHook as packages, with the mods that need them
  known.rs       recognises files put there by hand; sources/known_files.json
  places.rs      the standing check: one place per file, one loader per file
  txn.rs         journal, backups, crash recovery
  play.rs        finds and starts the launcher
  sets.rs        mod sets, all mods off and back on
  saves.rs       copies of the game saves, crash reports
  browser.rs     recognises mod files in the Downloads folder
  handoff.rs     a window on a mod's page, for sites where only people may download
src/             interface; pages/ has one file per page,
                 install.ts runs a one-click install, sound.ts makes the sounds
```

To add a source, implement `Source` in `sources/` and register it in `sources/mod.rs`, after opening the site and confirming it lists real GTA VI mods and permits automated downloads. To support another archive layout, add a case and a test in `plan.rs`.

```powershell
npm install
npx tauri dev          # run
cargo test             # in src-tauri
npx tauri build        # installer in src-tauri/target/release/bundle/nsis
```

### Release a new version

Raise `version` in `src-tauri/Cargo.toml` and push to `main`. GitHub Actions tests, builds, signs and releases it, using the body of the last commit as release notes. A push without a new version is only tested.

The workflow needs the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Without that exact key, installed copies refuse the update.

Data is in `%APPDATA%\app.palm.modmanager`: settings, records, backups, cache and `palm.log`. Set `PALM_DATA` to use another folder, for example for testing. Uninstalling Palm leaves your mods in place.

</details>

<p align="center">
  <img src="docs/readme/divider.svg" alt="Palm logo" width="100%">
</p>

<p align="center">
  <sub>Palm is an independent, fan-made tool. It is not made, approved or supported by Rockstar Games or Take-Two Interactive.<br>Grand Theft Auto and its names belong to their owners.</sub>
  <br><br>
  <a href="#top"><b>Back to top</b></a>
</p>
