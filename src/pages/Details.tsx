import { useEffect, useState } from "react";
import Markdown from "react-markdown";
import gfm from "remark-gfm";
import { ArrowLeft, ChevronLeft, ChevronRight, Copy, ExternalLink, Images, Languages } from "lucide-react";
import { ago, api, day, size, SOURCES, thumb, type ModInfo, type Release, type Report } from "../api";
import { byFeatured } from "./Discover";
import { ModUse } from "./Keys";
import { said } from "../modtext";
import { t, tr, translated } from "../i18n";
import { Art, Button, Category, Empty, Fav, Findings, Get, Link, Lists, ModCard, Modal, Tabs, useStore, verdictLook, verdictText, RunList } from "../ui";

const RAW: Record<string, (r: string) => string> = {
  github: (r) => `https://raw.githubusercontent.com/${r}/HEAD/`,
  codeberg: (r) => `https://codeberg.org/${r}/raw/HEAD/`,
  codefloe: (r) => `https://codefloe.com/${r}/raw/HEAD/`,
  gtahub: (r) => `https://git.gtahub.st/${r}/raw/HEAD/`,
  gitlab: (r) => `https://gitlab.com/${r}/-/raw/HEAD/`,
};
/** These sites turn Google Translate away. */
const NOT_TRANSLATED = ["codeberg", "codefloe"];
const absolute = (url: string | undefined, base: string) => {
  try {
    return new URL(url ?? "", base).href;
  } catch {
    return "";
  }
};

/** Text written by mod authors: no HTML, links open in the browser, pictures go through the cache. */
export function Text({ body, mod }: { body: string; mod: ModInfo }) {
  return (
    <div className="prose">
      <Markdown
        remarkPlugins={[gfm]}
        skipHtml
        components={{
          a: ({ href, children }) => {
            const url = absolute(href, `${mod.repoUrl}/blob/HEAD/`);
            return href?.startsWith("#") || !url.startsWith("https://") ? <span>{children}</span> : <Link url={url}>{children}</Link>;
          },
          img: ({ src, alt }) => {
            const url = absolute(typeof src === "string" ? src : "", RAW[mod.forge]?.(mod.repo) ?? "https://invalid/");
            return url ? <img src={thumb(url)} alt={alt ?? ""} loading="lazy" onError={(e) => (e.currentTarget.hidden = true)} /> : null;
          },
        }}
      >
        {body}
      </Markdown>
    </div>
  );
}

/** The mod's cover with the author's other pictures under it. Each opens large. */
function Gallery({ mod }: { mod: ModInfo }) {
  const [shots, setShots] = useState<string[]>([]);
  const [at, setAt] = useState<number | null>(null);
  useEffect(() => {
    let here = true;
    setShots([]);
    setAt(null);
    api.pictures(mod.uid).then((p) => here && setShots(p), () => {});
    return () => void (here = false);
  }, [mod.uid]);
  const n = shots.length;
  const label = (i: number) => t("Picture {n} of {total}", { n: i + 1, total: n });
  return (
    <div className="gallery">
      <button type="button" className="shot-big" disabled={!n} aria-label={t("View pictures of {name}", { name: mod.name })} onClick={() => setAt(0)}>
        <Art mod={mod} big />
        {n > 1 && (
          <span className="shot-count" aria-hidden>
            <Images size={14} /> {n}
          </span>
        )}
      </button>
      {n > 1 && (
        <div className="shots">
          {shots.map((u, i) => (
            <button key={u} type="button" aria-label={label(i)} title={label(i)} onClick={() => setAt(i)}>
              <img src={thumb(u, 240)} alt="" loading="lazy" decoding="async" />
            </button>
          ))}
        </div>
      )}
      {at !== null && n > 0 && (
        <Modal title={mod.name} onClose={() => setAt(null)}>
          <Viewer shots={shots} at={at} go={setAt} label={label(at)} />
        </Modal>
      )}
    </div>
  );
}

function Viewer({ shots, at, go, label }: { shots: string[]; at: number; go: (i: number) => void; label: string }) {
  const n = shots.length;
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const step = e.key === "ArrowLeft" ? n - 1 : e.key === "ArrowRight" ? 1 : 0;
      if (!step || n < 2 || e.altKey || e.ctrlKey || e.shiftKey || e.metaKey) return;
      e.preventDefault();
      go((at + step) % n);
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [at, n, go]);
  return (
    <div className="viewer">
      <img key={shots[at]} src={thumb(shots[at])} alt={label} />
      {n > 1 && (
        <div className="row">
          <button type="button" className="icon box" aria-label={t("Previous picture")} title={t("Previous picture")} onClick={() => go((at + n - 1) % n)}>
            <ChevronLeft size={18} />
          </button>
          <small className="soft" aria-live="polite">
            {t("{n} of {total}", { n: at + 1, total: n })}
          </small>
          <button type="button" className="icon box" aria-label={t("Next picture")} title={t("Next picture")} onClick={() => go((at + 1) % n)}>
            <ChevronRight size={18} />
          </button>
        </div>
      )}
    </div>
  );
}

/** `near` is the list the mod was opened from, in its order, for the arrows to the previous and next mod. */
export function Details({ uid, near, onBack }: { uid: string; near: string[] | null; onBack: () => void }) {
  const s = useStore();
  const set = s.boot.settings;
  const here = s.installed.find((i) => i.record.info.uid === uid);
  const listed = s.catalogue?.mods.find((m) => m.uid === uid);
  const mod = listed ?? here?.record.info;
  const words = listed?.runners ?? here?.runners;
  const repo = mod?.repo;
  /** Its page lists versions, but only a person may download there. */
  const byHand = !repo && ["gta6mods", "gta6modsfr", "libertycity", "vicemods"].includes(mod?.source ?? "");
  /** aVIary names the files itself when a repository holds several mods. */
  const listsFiles = !repo && mod?.source === "aviary";
  /** Its description is read from its page, like a README. */
  const told = !!repo || listsFiles || (byHand && mod?.source !== "gta6mods");
  const [rels, setRels] = useState<Release[] | null>(null);
  const [relError, setRelError] = useState("");
  const [tag, setTag] = useState("");
  const [about, setAbout] = useState<string | null>(null);
  const [report, setReport] = useState<Report | null>(null);
  const [view, setView] = useState("about");

  useEffect(() => {
    if (!repo && !byHand && !listsFiles) return setRels([]);
    api
      .releases(uid)
      .then((r) => {
        setRels(r);
        setTag((r.find((x) => !x.prerelease && x.assets.some((a) => !a.unusable)) ?? r[0])?.tag ?? "");
      })
      .catch((e) => setRelError(String(e)));
    if (!told) return;
    api
      .readme(uid)
      .then(setAbout)
      .catch((e) => setAbout(t("Could not load the description: {why}", { why: tr(String(e)) })));
  }, [uid, repo, byHand, listsFiles, told]);
  useEffect(() => void api.precheck(uid).then(setReport, () => {}), [uid, s.tick]);
  const at = near?.indexOf(uid) ?? -1;
  const prev = at > 0 ? near![at - 1] : null;
  const next = at >= 0 && at < near!.length - 1 ? near![at + 1] : null;
  const name = (u: string | null) => s.catalogue?.mods.find((m) => m.uid === u)?.name ?? "";
  // Left and Right step through the list, unless a text field or a dialog has the keys.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.shiftKey || e.metaKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
      const el = document.activeElement;
      if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement || (el as HTMLElement | null)?.isContentEditable || document.querySelector("dialog[open]")) return;
      const to = e.key === "ArrowLeft" ? prev : next;
      if (to) {
        e.preventDefault();
        s.stepMod(to);
      }
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [prev, next, s]);

  if (!mod)
    return (
      <Empty title={t("Mod not found")} text={t("It may have been removed from its source, or the list is still loading.")}>
        <Button onClick={onBack}>{t("Back")}</Button>
      </Empty>
    );
  const rel = rels?.find((r) => r.tag === tag);
  const busy = !!s.jobs[uid];
  const rest = (s.catalogue?.mods ?? []).filter((m) => m.uid !== uid).sort(byFeatured);
  const author = mod.author ? rest.filter((m) => m.author === mod.author).slice(0, 3) : [];
  const alike = ["other", "unsorted"].includes(mod.category) ? [] : rest.filter((m) => m.category === mod.category && !author.includes(m)).slice(0, 3);
  // A repository's page shows the README, which is the description.
  const source = mod.repoUrl || mod.page;
  const watch = report?.findings.filter((f) => f.level === "warn" || f.level === "block").length;

  return (
    <div className="details">
      <div className="row step">
        <Button kind="quiet" icon={<ArrowLeft size={16} />} onClick={onBack}>
          {t("Back")}
        </Button>
        {near && at >= 0 && (
          <>
            <span className="push" />
            <small className="soft">{t("{n} of {total}", { n: at + 1, total: near.length })}</small>
            <button type="button" className="icon box" disabled={!prev} aria-label={t("Previous mod: {name}", { name: name(prev) })} title={t("Previous mod: {name}", { name: name(prev) })} onClick={() => prev && s.stepMod(prev)}>
              <ChevronLeft size={18} />
            </button>
            <button type="button" className="icon box" disabled={!next} aria-label={t("Next mod: {name}", { name: name(next) })} title={t("Next mod: {name}", { name: name(next) })} onClick={() => next && s.stepMod(next)}>
              <ChevronRight size={18} />
            </button>
          </>
        )}
      </div>
      <div className="lead">
        <Gallery mod={mod} />
        <div>
          <Category id={mod.category} />
          <h1>{said(mod).name}</h1>
          {said(mod).name !== mod.name && <p className="soft">{t("Original name: {name}. Translated by Palm.", { name: mod.name })}</p>}
          <p className="soft">{t("by {author}", { author: mod.author || t("unknown") })}</p>
          <p>{said(mod).summary || (told && !repo ? "" : t("The author has not written a summary."))}</p>
          <div className="row">
            <Get mod={mod} big />
            <Fav mod={mod} />
            <Lists mod={mod} />
          </div>
          {(mod.beside || mod.program) && !here && !set.allowPrograms && (
            <p className="soft">
              {t("This mod comes with a program (.exe). Palm blocks those, because a program can harm your PC. You can get it from its page, or turn the blocking off in the settings.")}{" "}
              <button type="button" className="src-link" onClick={() => s.go("settings", "behaviour")}>
                {t("Open settings")}
              </button>
            </p>
          )}
          {report && !mod.beside && (
            <p className={`health ${report.verdict} ${verdictLook(report)}`}>
              <span className={`dot ${verdictLook(report)}`} />
              {verdictText(report)}
            </p>
          )}
        </div>
      </div>
      <Tabs
        label={t("About this mod")}
        value={view}
        onChange={setView}
        items={[
          ["about", t("Description")],
          ["versions", t("Versions and files")],
          ["checks", t("Checks"), watch],
        ]}
      />
      <div className="split">
        <section className="panel">
          {view === "about" && source && !NOT_TRANSLATED.includes(mod.forge) && (
            <div className="row">
              <Button kind="quiet" icon={<Languages size={15} />} title={t("Opens its page in Google Translate, in your browser")} onClick={() => void s.attempt(() => api.openUrl(translated(source)))}>
                {t("Translate with Google")}
              </Button>
              {about && (
                <Button kind="quiet" icon={<Copy size={15} />} title={t("Copies the description, so you can paste it into any translator")} onClick={() => void s.attempt(() => navigator.clipboard.writeText(about), t("Copied"))}>
                  {t("Copy description")}
                </Button>
              )}
            </div>
          )}
          {view === "versions" ? (
            relError ? (
              <p className="bad-text">{tr(relError)}</p>
            ) : !rels ? (
              <p className="soft">{t("Looking up versions.")}</p>
            ) : !rel ? (
              <p className="soft">{repo ? t("No releases.") : byHand ? t("The mod's page lists no versions. Its files are there.") : t("Its files are on the mod's own page.")}</p>
            ) : (
              <>
                <div className="bar">
                  <select value={tag} onChange={(e) => setTag(e.target.value)} aria-label={t("Version")}>
                    {rels.map((r) => (
                      <option key={r.tag} value={r.tag}>
                        {r.tag}
                        {r.prerelease ? ` ${t("(test version)")}` : ""}
                      </option>
                    ))}
                  </select>
                  <small>{t("Released {date}", { date: day(rel.at) })}</small>
                </div>
                <ul className="assets">
                  {rel.assets.map((a) => (
                    <li key={a.name} className={a.unusable ? "off" : ""}>
                      <div>
                        <b className="path">{a.name}</b>
                        <small>{[a.size ? size(a.size) : "", tr(a.unusable)].filter(Boolean).join(". ")}</small>
                      </div>
                      {!a.unusable && (set.allowPrograms || here || !(mod.beside || mod.program)) && (
                        <Button
                          disabled={busy || !s.boot.runner}
                          onClick={() => s.install({ key: uid, name: mod.name, tag: rel.tag, asset: a.name })}
                        >
                          {mod.beside || /\.(exe|msi|msix|scr|com|pif)$/i.test(a.name) ? t("Download") : t("Install")}
                        </Button>
                      )}
                    </li>
                  ))}
                </ul>
                {byHand && !rel.assets.length && (
                  <div className="row">
                    {rel === rels[0] ? (
                      <p className="soft">{t("This is the newest version.")}</p>
                    ) : (
                      <>
                        <p className="soft">{t("An older version. GTA6-Mods.io links only to the newest file, so you can read about this one but not install it.")}</p>
                        <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(`${mod.page}#changelog`))}>
                          {t("See it on the page")}
                        </Button>
                      </>
                    )}
                  </div>
                )}
                {rel.notes && (
                  <>
                    <h2>{t("What changed")}</h2>
                    <Text body={rel.notes} mod={mod} />
                  </>
                )}
              </>
            )
          ) : view === "checks" ? (
            <>
              {report ? <Findings list={report.findings} /> : <p className="soft">{t("Checking.")}</p>}
              {report?.findings.some((f) => f.level === "warn" || f.level === "block") && (
                <p>
                  <Button
                    onClick={() =>
                      s.askAi({
                        tried: t("I looked at {name} in Palm before installing it.", { name: mod.name }),
                        mod,
                        findings: report.findings.filter((f) => f.level === "warn" || f.level === "block"),
                      })
                    }
                  >
                    {t("Ask an AI")}
                  </Button>
                </p>
              )}
              {mod.works.length > 0 && (
                <>
                  <h2>{t("Test results")}</h2>
                  <dl className="facts">
                    {mod.works.map((w) => (
                      <div key={w.build}>
                        <dt>{w.name || w.build}</dt>
                        <dd>
                          {t("{yes} of {n} say it works", { yes: w.yes, n: w.n })}
                        </dd>
                      </div>
                    ))}
                  </dl>
                </>
              )}
            </>
          ) : about === null && told ? (
            <p className="soft">{t("Loading the description.")}</p>
          ) : about ? (
            <Text body={about} mod={mod} />
          ) : (
            <p className="soft">{told ? t("The author has not written a description.") : t("The full description is on the mod's page.")}</p>
          )}
        </section>
        <aside className="panel">
          {here && <ModUse uid={uid} />}
          <dl className="facts">
            <dt>{t("Version")}</dt>
            <dd>{here?.record.version ? t("{version} installed", { version: here.record.version }) : (rel?.tag ?? mod.version ?? t("unknown"))}</dd>
            <dt>{t("Updated")}</dt>
            <dd>{ago(mod.updated)}</dd>
            <dt>{t("Licence")}</dt>
            <dd>{mod.licence ?? t("not stated")}</dd>
            <dt>{t("Listed by")}</dt>
            <dd>{t(SOURCES[mod.source] ?? mod.source)}</dd>
          </dl>
          {words && (
            <>
              <h3>{t("Works on your runner?")}</h3>
              <RunList words={words} />
            </>
          )}
          <div className="row">
            {mod.archived && <span className="tag">{t("No longer maintained")}</span>}
          </div>
          <div className="row">
            {mod.page && (
              <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(mod.page))}>
                {t("Original page")}
              </Button>
            )}
            {mod.repoUrl && mod.repoUrl !== mod.page && (
              <Button icon={<ExternalLink size={15} />} onClick={() => void s.attempt(() => api.openUrl(mod.repoUrl))}>
                {t("Repository")}
              </Button>
            )}
            {mod.source === "link" && (
              <Button
                kind="quiet"
                onClick={() =>
                  void s.attempt(async () => {
                    await api.removeLink(uid);
                    await s.refreshCatalogue(false);
                    onBack();
                  })
                }
              >
                {t("Remove my link")}
              </Button>
            )}
          </div>
        </aside>
      </div>
      {[[t("More by {author}", { author: mod.author }), author] as const, [t("Similar mods"), alike] as const].map(
        ([title, list]) =>
          list.length > 0 && (
            <section key={title}>
              <h2>{title}</h2>
              <div className="grid">
                {list.map((m) => (
                  <ModCard key={m.uid} mod={m} />
                ))}
              </div>
            </section>
          ),
      )}
    </div>
  );
}
