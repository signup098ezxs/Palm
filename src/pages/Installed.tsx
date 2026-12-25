import { useEffect, useState, type ReactNode } from "react";
import { ArrowUpCircle, ChevronDown, Download, ExternalLink, FolderOpen, Info, Wrench, X } from "lucide-react";
import { api, day, size, SOURCES, type ModInfo, type Foundation, type Installed, type Loose, type ModSets, type Preview, type Rec, type Release, type Spot } from "../api";
import { Button, Get, Modal, Switch, useStore } from "../ui";
import { Text } from "./Details";
import { fields, IniForm } from "./IniForm";
import { Checks, TakeOver, BROUGHT, COMES, Menus } from "./Loaders";
import { t, tn, tr } from "../i18n";

const base = (p: string) => p.replace(/^.*[\\/]/, "");
const bare = (v: string | null) => (v ?? "").replace(/^v/i, "");

/** What the waiting update brings: the notes of every version newer than the installed one. */
export function WhatsNew({ of: r }: { of: { id: string; info: ModInfo; version: string | null } }) {
  const s = useStore();
  const to = s.updates?.updates[r.id] ?? s.updates?.kept?.[r.id];
  const [open, setOpen] = useState(false);
  const [rels, setRels] = useState<Release[] | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    if (open) api.releases(r.info.uid).then(setRels, (e) => setError(String(e)));
  }, [open, r.info.uid]);
  if (!to) return null;
  const first = Math.max(0, rels?.findIndex((x) => bare(x.tag) === bare(to.tag)) ?? 0);
  const have = rels?.findIndex((x) => bare(x.tag) === bare(r.version)) ?? -1;
  // Up to the installed version; when that one is not listed, the new version alone.
  const news = rels?.slice(first, have > first ? have : first + 1) ?? [];
  const title = t("What is new in {version}", { version: to.tag });
  return (
    <>
      <button type="button" className="icon box" aria-label={title} title={title} onClick={() => setOpen(true)}>
        <Info size={18} />
      </button>
      {open && (
        <Modal
          wide
          title={`${r.info.name}: ${title}`}
          onClose={() => setOpen(false)}
          foot={
            <Button
              kind="main"
              disabled={!!s.jobs[r.info.uid]}
              onClick={() => {
                setOpen(false);
                s.install({ key: r.info.uid, name: r.info.name });
              }}
            >
              {t("Update")}
            </Button>
          }
        >
          <p className="soft">{t("You have {version}.", { version: r.version ?? t("an unknown version") })}</p>
          {error ? (
            <p className="bad-text">{error}</p>
          ) : !rels ? (
            <p className="soft">{t("Looking up versions.")}</p>
          ) : !news.length ? (
            <p className="soft">{t("The source lists no notes for this version.")}</p>
          ) : (
            news.map((x) => (
              <section key={x.tag}>
                <h2>
                  {x.tag} {x.at && <small className="soft">{day(x.at)}</small>}
                </h2>
                {x.notes ? <Text body={x.notes} mod={r.info} /> : <p className="soft">{t("The source lists no notes for this version.")}</p>}
              </section>
            ))
          )}
        </Modal>
      )}
    </>
  );
}

const files = (n: number) => tn(n, "1 file", "{n} files");
export function Remove({ mod, onClose }: { mod: Installed; onClose: () => void }) {
  const s = useStore();
  const [p, setP] = useState<Preview | null>(null);
  const [all, setAll] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const { id, info } = mod.record;
  useEffect(() => void api.uninstallPreview(id).then(setP, (e) => setError(String(e))), [id]);

  const go = async () => {
    setBusy(true);
    try {
      const kept = await api.uninstall(id, all);
      s.toast(kept.length ? tn(kept.length, "Uninstalled. 1 file changed since the install stayed in place.", "Uninstalled. {n} files changed since the install stayed in place.") : t("Uninstalled"));
      onClose();
      await s.reload();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t("Uninstall {name}?", { name: info.name })}
      onClose={onClose}
      locked={busy}
      foot={
        <>
          <Button onClick={onClose} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button kind="danger" busy={busy} disabled={!p} onClick={go}>
            {t("Uninstall")}
          </Button>
        </>
      }
    >
      {error && (
        <p className="bad-text" role="alert">
          {tr(error)}
        </p>
      )}
      {p && (
        <>
          {p.dependents.length > 0 && (
            <p className="bad-text">{t("These mods need it and will stop working: {list}", { list: p.dependents.join(", ") })}</p>
          )}
          <p>
            {p.restore.length
              ? t("{remove} will be removed, and the originals of {restore} put back. Palm keeps a backup, so you can undo this in Settings.", { remove: files(p.remove.length), restore: files(p.restore.length) })
              : t("{remove} will be removed. Palm keeps a backup, so you can undo this in Settings.", { remove: files(p.remove.length) })}
          </p>
          {p.kept.length > 0 && <p className="soft">{t("{files} in your game folder changed since, probably through a game update, so Palm leaves them as they are.", { files: files(p.kept.length) })}</p>}
      {p.missing.length > 0 && <p className="soft">{t("Already gone: {files}.", { files: files(p.missing.length) })}</p>}
          {p.changed.length > 0 && (
            <>
              <p>{t("Changed since install, by you or by the mod:")}</p>
              <ul className="paths">
                {p.changed.map((f) => (
                  <li key={f}>{f}</li>
                ))}
              </ul>
              <label className="check">
                <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} /> {t("Remove these too")}
              </label>
            </>
          )}
        </>
      )}
    </Modal>
  );
}

/** Edit the text files a mod keeps its options in. */
export function Options({ id, name, paths, onClose }: { id: string; name: string; paths: string[]; onClose: () => void }) {
  const s = useStore();
  const [path, setPath] = useState(paths[0]);
  const [was, setWas] = useState<string | null>(null);
  const [now, setNow] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  // A form where the file is a list of options; the plain text is always one click away.
  const [plain, setPlain] = useState(false);
  const form = !plain && /\.(ini|cfg|conf|toml)$/i.test(path) && fields(now).length > 0;
  useEffect(() => {
    setWas(null);
    setError("");
    api.readOptions(id, path).then(
      (t) => {
        setWas(t);
        // A text box has no carriage returns; they are put back on saving.
        setNow(t.replace(/\r\n/g, "\n"));
      },
      (e) => setError(String(e)),
    );
  }, [id, path]);
  const changed = was !== null && now !== was.replace(/\r\n/g, "\n");
  const save = async () => {
    setBusy(true);
    try {
      await api.writeOptions(id, path, was!, was!.includes("\r\n") ? now.replace(/\n/g, "\r\n") : now);
      s.toast(t("{name} saved", { name: base(path) }));
      onClose();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };
  return (
    <Modal
      wide
      title={t("{name} settings", { name })}
      onClose={onClose}
      locked={busy}
      dirty={changed}
      foot={
        <>
          <Button onClick={onClose} disabled={busy}>
            {changed ? t("Discard changes") : t("Close")}
          </Button>
          <Button kind="main" busy={busy} disabled={!changed} onClick={save}>
            {t("Save")}
          </Button>
        </>
      }
    >
      {paths.length > 1 && (
        <select value={path} disabled={changed} onChange={(e) => setPath(e.target.value)} aria-label={t("File")}>
          {paths.map((p) => (
            <option key={p} value={p}>
              {base(p)}
            </option>
          ))}
        </select>
      )}
      {error && (
        <p className="bad-text" role="alert">
          {tr(error)}
        </p>
      )}
      {was !== null && /\.(ini|cfg|conf|toml)$/i.test(path) && fields(now).length > 0 && (
        <div className="row">
          <small className="path">{path}</small>
          <Button kind="quiet" onClick={() => setPlain(!plain)}>
            {plain ? t("Show as a form") : t("Edit as text")}
          </Button>
        </div>
      )}
      {was !== null && (form ? <IniForm key={path} text={now} onChange={setNow} /> : <textarea className="edit" spellCheck={false} aria-label={base(path)} value={now} onChange={(e) => setNow(e.target.value)} />)}
      <p className="soft">{t("Most mods read this when the game starts. What each line does is up to the mod's author.")}</p>
    </Modal>
  );
}

/** An own mod whose page no source lists, or lists under another name: its repository says which one it is. */
export function LinkTo({ rec }: { rec: Rec }) {
  const s = useStore();
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true);
    const ok = await s.attempt(async () => {
      const m = await api.addLink(link);
      // First, so that no update can take the place of the user's own build.
      await api.setKeep(rec.id, true);
      await api.linkMod(rec.id, m.uid);
    }, t("Linked"));
    // The new listing gets its picture and its checks, then the row shows them.
    if (ok) await s.refreshCatalogue(false);
    await s.reload();
    setBusy(false);
    if (ok) void s.checkUpdates();
  };
  return (
    <div className="keep">
      <label className="field">
        {t("Is this mod on GitHub? Paste its address")}
        <span className="row">
          <input style={{ flex: 1 }} value={link} disabled={busy} placeholder="https://github.com/name/mod" spellCheck={false} onChange={(e) => setLink(e.target.value)} onKeyDown={(e) => e.key === "Enter" && link.trim() && void go()} />
          <Button kind="fix" icon={<Wrench size={15} />} disabled={busy || !link.trim()} onClick={() => void go()}>
            {t("Link")}
          </Button>
        </span>
      </label>
      <p className="soft">{t("The mod then has its page and its picture. Your files stay as they are: Palm turns on Keep this version, so a new release shows only as a hint.")}</p>
    </div>
  );
}

/** An own mod, one no source lists: its name, and other own mods to fold into it. */
export function Own({ rec, matches }: { rec: Rec; matches: ModInfo[] }) {
  const s = useStore();
  const [name, setName] = useState(rec.info.name);
  const others = s.installed.filter((m) => m.record.id !== rec.id && m.record.info.source === "file" && m.record.runnerDir === rec.runnerDir);
  const after = async (f: () => Promise<unknown>, done: string) => {
    await s.attempt(f, done);
    await s.reload();
  };
  const save = () => {
    const now = name.trim();
    if (now && now !== rec.info.name) void after(() => api.renameMod(rec.id, now), t("Renamed"));
  };
  return (
    <div className="keep">
      <p className="soft">{t("Your own mod: Palm did not get it from a source. It still has a switch, a note, backups and undo, and updates once you enter where they come from below.")}</p>
      {matches.length > 0 && (
        <div className="match">
          <b>{t("Palm lists a mod by this name")}</b>
          <p className="soft">{t("If this is it, link them: the mod then has its page, its checks and its updates. Your files stay as they are, and the next update check offers the newest version.")}</p>
          <div className="row">
            {matches.map((m) => (
              <Button
                key={m.uid}
                kind="fix"
                icon={<Wrench size={15} />}
                title={m.repoUrl || m.page}
                onClick={() =>
                  void after(() => api.linkMod(rec.id, m.uid), t("Linked to {name}", { name: m.name }))
                    // Its version is unknown, so its source is asked at once: the row then shows what is out.
                    .then(() => s.checkUpdates())
                }
              >
                {t("This is {name} ({source})", { name: m.name, source: t(SOURCES[m.source] ?? m.source) })}
              </Button>
            ))}
          </div>
        </div>
      )}
      <label className="field">
        {t("Name")}
        <input maxLength={80} value={name} onChange={(e) => setName(e.target.value)} onBlur={save} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
      </label>
      {others.length > 0 && (
        <label className="field">
          {t("Add the files of another own mod")}
          <select
            value=""
            onChange={(e) => {
              const o = others.find((m) => m.record.id === e.target.value);
              if (o) void after(() => api.mergeMods(rec.id, [o.record.id]), t("{name} is now part of {into}", { name: o.record.info.name, into: rec.info.name }));
            }}
          >
            <option value="" disabled>
              {t("Choose one")}
            </option>
            {others.map((m) => (
              <option key={m.record.id} value={m.record.id}>
                {m.record.info.name}
              </option>
            ))}
          </select>
        </label>
      )}
    </div>
  );
}

/** Who decides about updates: "Keep this version", and "Change source" for another repository such as a fork. */
export function Keep({ rec }: { rec: Rec }) {
  const s = useStore();
  const now = rec.updateFrom?.repoUrl ?? "";
  const [link, setLink] = useState(now);
  const [busy, setBusy] = useState(false);
  const run = async (f: () => Promise<unknown>, done: string) => {
    setBusy(true);
    await s.attempt(f, done);
    await s.reload();
    setBusy(false);
  };
  return (
    <div className="keep">
      <div className="row">
        <Switch
          on={rec.keep}
          disabled={busy}
          label={t("Keep this version")}
          onChange={(v) => void run(() => api.setKeep(rec.id, v), v ? t("Palm keeps this version") : t("Updates for this mod are back on"))}
        />
        <b>{t("Keep this version")}</b>
      </div>
      <p className="soft">
        {rec.selfBuilt
          ? t("Its files changed since Palm installed them, for example a translation or your own build. Palm keeps this version and asks before any update.")
          : t("Leaves it out of Update all. A new version shows as a hint, and updating asks first.")}
      </p>
      <label className="field">
        {t("Updates come from")}
        <input value={link} placeholder={rec.info.repoUrl || "https://github.com/owner/name"} aria-label={t("Updates come from")} onChange={(e) => setLink(e.target.value)} />
      </label>
      <div className="row">
        <Button disabled={busy || !link.trim() || link.trim() === now} onClick={() => void run(() => api.setSource(rec.id, link.trim()), t("Updates now come from {link}", { link: link.trim() }))}>
          {t("Change source")}
        </Button>
        {now && (
          <Button
            kind="quiet"
            disabled={busy}
            onClick={() => {
              setLink("");
              void run(() => api.setSource(rec.id, null), t("Updates come from the mod's own listing again"));
            }}
          >
            {t("Use the original source")}
          </Button>
        )}
      </div>
      <p className="soft">{t("Paste a GitHub link, for example a fork with a translation. Palm then looks for updates there.")}</p>
    </div>
  );
}

/** Switch a whole selection of mods at once. `brief` only offers sets that exist. */
export function Sets({ brief }: { brief?: boolean }) {
  const s = useStore();
  const [all, setAll] = useState<ModSets | null>(null);
  const [name, setName] = useState<string | null>(null);
  const [drop, setDrop] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => void api.modSets().then(setAll, () => setAll(null)), [s.tick]);
  const run = async (action: Parameters<typeof api.setAction>[0], n = "", done?: string) => {
    setBusy(true);
    const ok = await s.attempt(() => api.setAction(action, n), done);
    await s.reload();
    setBusy(false);
    return ok;
  };
  if (!all || !s.boot.runner) return null;
  const stop = busy || s.boot.runner.running;
  const free = (name ?? "").trim();
  const save = () => void run("save", free, t("{name} saved", { name: free })).then((ok) => ok && setName(null));
  return (
    <div className="sets" role="group" aria-label={t("Mod sets")}>
      <b>{t("Mod sets")}</b>
      <Button
        kind={all.paused ? "main" : "plain"}
        disabled={stop}
        onClick={() => void (all.paused ? run("back", "", t("Your mods are back on")) : run("off", "", t("All mods are off. Turn them back on here.")))}
      >
        {all.paused ? t("Turn mods back on") : t("Turn all mods off")}
      </Button>
      <div className="chips">
        {all.sets.map((x) => (
          <span key={x.name} className="chip">
            <button type="button" aria-pressed={x.active} disabled={stop} title={t("Turn on only the mods in {name}", { name: x.name })} onClick={() => void run("use", x.name, t("{name} is on", { name: x.name }))}>
              {x.name}
            </button>
            {!brief && (
              <button type="button" className="icon" aria-label={t("Delete the set {name}", { name: x.name })} onClick={() => setDrop(x.name)}>
                <X size={13} />
              </button>
            )}
          </span>
        ))}
      </div>
      {!brief && (
        <Button kind="quiet" disabled={busy} onClick={() => setName("")}>
          {t("Save as a set")}
        </Button>
      )}
      {name !== null && (
        <Modal
          title={t("Save as a set")}
          onClose={() => setName(null)}
          foot={
            <Button kind="main" busy={busy} disabled={!free} onClick={save}>
              {all.sets.some((x) => x.name === free) ? t("Replace set") : t("Save set")}
            </Button>
          }
        >
          <label className="field">
            {t("Name")}
            <input data-focus maxLength={40} value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && free && save()} placeholder={t("Realistic")} />
          </label>
          <p className="soft">{t("Palm remembers which mods are on now. Choosing the set later turns exactly those on and every other mod off, including mods you add after today.")}</p>
        </Modal>
      )}
      {drop && (
        <Modal
          title={t("Delete the set {name}?", { name: drop })}
          onClose={() => setDrop("")}
          foot={
            <>
              <Button onClick={() => setDrop("")}>{t("Cancel")}</Button>
              <Button kind="danger" busy={busy} onClick={() => void run("delete", drop).then(() => setDrop(""))}>
                {t("Delete set")}
              </Button>
            </>
          }
        >
          <p>{t("Your mods stay installed and stay as they are.")}</p>
        </Modal>
      )}
    </div>
  );
}

/** A reminder the user writes for themself, such as the key that opens a menu. */
export function Note({ uid, name }: { uid: string; name: string }) {
  const s = useStore();
  const { settings } = s.boot;
  const was = settings.notes[uid] ?? "";
  const [text, setText] = useState(was);
  const save = () => {
    const now = text.trim();
    if (now === was) return;
    const { [uid]: _, ...notes } = settings.notes;
    if (now) notes[uid] = now;
    void s.attempt(async () => s.setBoot(await api.saveSettings({ ...settings, notes })), now ? t("Note saved") : t("Note removed"));
  };
  return (
    <label className="field">
      {t("Your note")}
      <input
        maxLength={200}
        value={text}
        aria-label={t("Your note on {name}", { name })}
        placeholder={t("For example, the key that opens its menu")}
        onChange={(e) => setText(e.target.value)}
        onBlur={save}
        onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
      />
    </label>
  );
}

/** VISE or ViceHook as one package: version, update, on or off, and which mods need it. */
export function Base({ f, flag }: { f: Foundation; flag?: ReactNode }) {
  const s = useStore();
  const [open, setOpen] = useState(false);
  const [ask, setAsk] = useState(false);
  const [busy, setBusy] = useState(false);
  const running = s.boot.runner?.running;
  const rec = s.installed.find((m) => m.record.id === f.record)?.record;
  const update = rec ? s.updates?.updates[rec.id] ?? s.updates?.kept?.[rec.id] : s.updates?.updates[`foundation:${f.id}`];
  // Put there by hand it has no record; the list of mods knows its page all the same.
  const about = rec?.info ?? s.catalogue?.mods.find((m) => m.uid === f.uid);
  const needed = f.neededBy.length > 0;
  const switchTo = async (on: boolean) => {
    setAsk(false);
    setBusy(true);
    await s.attempt(async () => {
      if (f.id === "vise") return api.toggleVise(on);
      if (rec) return api.setEnabled(rec.id, on);
      // The copy that is on, or the one parked, by its exact name.
      const file = f.files.find((p) => (on ? /\.(off|disabled)$/i.test(p) || /[\\/]\.disabled[\\/]/.test(p) : /[\\/]vicehook\.dll$/i.test(p)));
      if (file) await api.toggleFile(file, on);
    });
    await s.reload();
    setBusy(false);
  };
  const adopt = async () => {
    setBusy(true);
    await s.attempt(() => api.adoptBase(f.id), t("Palm now manages it"));
    await s.reload();
    setBusy(false);
  };
  const state = !f.present
    ? f.id === "vicehook" && f.viaVise
      ? t("Not installed by itself. VISE brings a ViceHook bridge, so mods that need ViceHook still load.")
      : t("Not installed")
    : f.fixed
      ? [f.version, t(f.files.length ? BROUGHT : COMES)].filter(Boolean).join(" · ")
      : [f.version ?? t("version unknown"), rec ? (rec.adopted ? t("managed by Palm") : t("installed by Palm")) : t("installed by hand")].join(" · ");
  return (
    <li className={`mod base ${open ? "open" : ""} ${f.present && !f.enabled ? "dim" : ""} ${update && f.present ? "has-update" : ""}`}>
      <div className="line">
        <div className="who">
          <b>
            {f.name}
            {update && f.present && (
              <button type="button" className="pill" disabled={running || !!s.jobs[f.uid]} title={t("Update {name}", { name: f.name })} onClick={() => s.install({ key: f.uid, name: f.name })}>
                <ArrowUpCircle size={13} aria-hidden /> {t("Update: {version}", { version: update.tag })}
              </button>
            )}
          </b>
          <small>{state}</small>
          <small>{needed ? t("Needed by: {list}", { list: f.neededBy.join(", ") }) : t("No installed mod names it as needed.")}</small>
          {f.id === "vicehook" && f.present && f.enabled && f.viaVise && <small>{t("Runs side by side with VISE: VISE notices this ViceHook and leaves its own bridge out.")}</small>}
        </div>
        {flag}
        {f.present && about && <WhatsNew of={{ id: rec?.id ?? `foundation:${f.id}`, info: about, version: rec?.version ?? f.version }} />}
        {update && f.present && (
          <Button kind="main" icon={<Download size={15} />} disabled={running || !!s.jobs[f.uid]} onClick={() => s.install({ key: f.uid, name: f.name })}>
            {t("Update to {version}", { version: update.tag })}
          </Button>
        )}
        {!f.present && (needed || f.id === "vise") && !(f.id === "vicehook" && f.viaVise) && <Get mod={{ uid: f.uid, name: f.name }} />}
        {f.id === "vise" && f.present && !f.fixed && !f.files.some((p) => /xinput1_4\.dll/i.test(p)) && (
          <Button kind="fix" icon={<Wrench size={15} />} disabled={busy || running || !!s.jobs[f.uid]} title={t("Its loader file xinput1_4.dll is missing, so it cannot load")} onClick={() => s.install({ key: f.uid, name: f.name })}>
            {t("Repair")}
          </Button>
        )}
        {f.fixed && <TakeOver f={f} />}
        {f.present && !f.fixed && !rec && f.enabled && (
          <Button kind="fix" icon={<Wrench size={15} />} disabled={busy || running} title={t("Palm then manages {name} like a mod it installed: with uninstall, backups and undo. No file is changed.", { name: f.name })} onClick={() => void adopt()}>
            {t("Let Palm manage it")}
          </Button>
        )}
        {f.present && !f.fixed && (
          <Switch
            on={f.enabled}
            disabled={busy || running}
            label={f.enabled ? t("Turn off {name}", { name: f.name }) : t("Turn on {name}", { name: f.name })}
            onChange={(v) => (!v && needed ? setAsk(true) : void switchTo(v))}
          />
        )}
        {f.present && (
          <button type="button" className="icon" aria-expanded={open} aria-label={t("Details of {name}", { name: f.name })} onClick={() => setOpen(!open)}>
            <ChevronDown size={18} />
          </button>
        )}
      </div>
      <Checks f={f} />
      <Menus f={f} />
      {open && (
        <div className="more">
          <p className="soft">{f.id === "vise" ? t("VISE loads the plugins in plugins and the scripts in scripts. It is not a mod but the ground mods stand on.") : t("ViceHook loads the .asi files beside it in mods. It is not a mod but the ground mods stand on.")}</p>
          {!rec && !f.fixed && <p className="soft">{t("Installed by hand: Palm shows it and can switch and update it. Let Palm manage it adds uninstall, backups and undo, and changes no file.")}</p>}
          <details open>
            <summary>{files(f.files.length)}</summary>
            <ul className="paths">
              {f.files.map((p) => (
                <li key={p}>{p}</li>
              ))}
            </ul>
          </details>
          <div className="row">
            <Button onClick={() => s.openMod(f.uid)}>{t("Details")}</Button>
            <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(`https://github.com/${f.uid.replace(/^github:/, "")}`))}>
              {t("Original page")}
            </Button>
            {f.files[0] && (
              <Button icon={<FolderOpen size={15} />} onClick={() => void s.attempt(() => api.reveal(dirOf(f.files[0])))}>
                {t("Open folder")}
              </Button>
            )}
          </div>
        </div>
      )}
      {ask && (
        <Modal
          title={t("Turn off {name}?", { name: f.name })}
          onClose={() => setAsk(false)}
          foot={
            <>
              <Button onClick={() => setAsk(false)}>{t("Cancel")}</Button>
              <Button kind="danger" onClick={() => void switchTo(false)}>
                {t("Turn off anyway")}
              </Button>
            </>
          }
        >
          <p>{t("These mods need {name} and stop working until you turn it back on:", { name: f.name })}</p>
          <ul className="paths">
            {f.neededBy.map((n) => (
              <li key={n}>{n}</li>
            ))}
          </ul>
        </Modal>
      )}
    </li>
  );
}

const dirOf = (p: string) => p.replace(/[\\/][^\\/]+$/, "");
const folderOf = (p: string) => p.replace(/[\\/][^\\/]+$/, "").replace(/^.*[\\/]/, "");

/** The standing check of the runner's folders: one place per file. */
export function Places({ list }: { list: Spot[] }) {
  const s = useStore();
  const [busy, setBusy] = useState(false);
  const run = async (f: () => Promise<unknown>, done: string) => {
    setBusy(true);
    await s.attempt(f, done);
    await s.reload();
    setBusy(false);
  };
  if (!list.length) return null;
  const stop = busy || s.boot.runner?.running;
  const button = (fix: Spot["fix"]) => {
    switch (fix.action) {
      case "park":
        return <Button disabled={stop} onClick={() => void run(() => api.toggleFile(fix.path, false), t("That copy is off"))}>{t("Turn off the copy in {folder}", { folder: folderOf(fix.path) })}</Button>;
      case "move":
        return <Button disabled={stop} onClick={() => void run(() => api.moveFile(fix.path), t("Moved"))}>{t("Move to {folder}", { folder: folderOf(fix.to) })}</Button>;
      case "get":
        return <Button kind="main" disabled={stop || !!s.jobs[fix.uid]} onClick={() => s.install({ key: fix.uid, name: fix.name })}>{t("Get {name}", { name: fix.name })}</Button>;
    }
  };
  return (
    <section>
      <h2>{t("Your folders")}</h2>
      <ul className="findings">
        {list.map((x, i) => (
          <li key={i} className="warn">
            <div>
              <b>{tr(x.title)}</b>
              <p>{tr(x.detail)}</p>
              <ul className="paths">
                {x.files.map((f) => (
                  <li key={f}>{f}</li>
                ))}
              </ul>
              <div className="row">{button(x.fix)}</div>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Files recognised as the same mod count as one mod. */
export function byMod(list: Loose[]): Loose[][] {
  const by = new Map<string, Loose[]>();
  for (const f of list) by.set(f.known?.uid ?? f.path, [...(by.get(f.known?.uid ?? f.path) ?? []), f]);
  return [...by.values()];
}

/** Files in the runner's folders that Palm does not manage yet. Not a list of their own: each is a row in
 * Your mods with one click to resolve it. Files recognised as the same mod form one row. */
export function Unmanaged({ list }: { list: Loose[] }) {
  const s = useStore();
  const [busy, setBusy] = useState(false);
  const [shown, setShown] = useState("");
  const run = async (f: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    await s.attempt(f, done);
    await s.reload();
    setBusy(false);
  };
  if (!list.length) return null;
  const stop = busy || s.boot.runner?.running;
  const groups = byMod(list);
  return (
    <ul className="mods" aria-label={t("Not managed yet")}>
        {groups.map((g) => {
          const [f] = g;
          const k = f.known;
          const on = g.some((x) => x.enabled);
          const about = k
            ? k.exact
              ? k.version
                ? t("Version {version}. Manage it to get updates.", { version: k.version })
                : t("Matches a release Palm knows.")
              : t("Changed or self-built: it matches no release Palm knows. Managing it keeps this version.")
            : t("Not managed yet. One click makes it your own mod, with a name, a note, a switch and backups.");
          const says = new Set(g.map((x) => x.stated).filter(Boolean));
          const open = shown === f.path;
          return (
            <li key={f.path} className={`mod loose ${open ? "open" : ""} ${on ? "" : "dim"}`}>
              <div className="line">
                <div className="who">
                  <b>{k ? t("{name}, installed by hand", { name: k.name }) : f.name.replace(/\.[^.]+$/, "")}</b>
                  <small>
                    {[about, says.size === 1 && t("Its file says version {version}", { version: [...says][0]! }), g.map((x) => x.name).join(", "), size(g.reduce((n, x) => n + x.size, 0)), g.some((x) => x.shadowed) && t("Skipped, because another file has the same name")]
                      .filter(Boolean)
                      .join(" · ")}
                  </small>
                </div>
                <Button kind="fix" icon={<Wrench size={15} />} disabled={stop} title={t("Palm then manages it: with a name, a note, backups, undo and uninstall. No file is changed.")} onClick={() => void run(() => api.adopt(g.map((x) => x.path)), t("Palm now manages it"))}>
                  {k ? t("Manage") : t("Make it my own mod")}
                </Button>
                <Switch
                  on={on}
                  disabled={stop}
                  label={on ? t("Turn off {name}", { name: k?.name ?? f.name }) : t("Turn on {name}", { name: k?.name ?? f.name })}
                  onChange={(v) => void run(async () => {
                    for (const x of g.filter((x) => x.enabled !== v)) await api.toggleFile(x.path, v);
                  })}
                />
                <button type="button" className="icon" aria-expanded={open} aria-label={t("Details of {name}", { name: k?.name ?? f.name })} onClick={() => setShown(open ? "" : f.path)}>
                  <ChevronDown size={18} />
                </button>
              </div>
              {open && (
                <div className="more">
                  <p className="soft">
                    {f.slot === "native"
                      ? t("Palm found this in a mods folder. The runner or ViceHook loads it when the game starts.")
                      : t("Palm found this in a folder VISE loads when the game starts.")}{" "}
                    {t("Palm did not install it, so it knows no version and no source.")}
                  </p>
                  <ul className="paths">
                    {g.map((x) => (
                      <li key={x.path}>{x.path}</li>
                    ))}
                  </ul>
                  <div className="row">
                    {k && <Button onClick={() => s.openMod(k.uid)}>{t("Details")}</Button>}
                    <Button icon={<FolderOpen size={15} />} onClick={() => void s.attempt(() => api.reveal(dirOf(f.path)))}>
                      {t("Open folder")}
                    </Button>
                  </div>
                </div>
              )}
            </li>
          );
        })}
    </ul>
  );
}
