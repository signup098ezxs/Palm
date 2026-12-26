// One click from "Install" to installed: download, check, place the files. It stops only
// when the user has something to decide.
import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, VICEHOOK, VISE, type Blocked, type From, type Installed, type Item, type Review, type Word } from "./api";
import { play } from "./sound";
import { t, tr } from "./i18n";

/** A failed install, for "Ask an AI". */
export type Failed = { uid: string; name: string; tag?: string; error: string };

export type Job = { phase: "start" | "download" | "verify" | "ask" | "install" | "done"; pct: number };
export type Target = { key: string; name: string; tag?: string; asset?: string; from?: From };
export type Ask = { name: string; review?: Review; manual?: string; site?: boolean; uid?: string; /** Nothing, or nothing good, is known about the runner in use. */ word?: Word; /** Windows Security blocked the download. */ blocked?: Blocked; /** It holds a program and the user has not allowed that. The path: a file of their own. */ program?: { path?: string }; answer: (a: Answer) => void };
/** Go on with this review, get VISE or another mod it needs first, use a file the user downloaded, say that the file is a program, or stop. */
export type Answer = { token: string } | { path: string } | { dep: string; name: string } | "vise" | "go" | "program" | null;

/** How to get the installed version of a mod once more: from Palm's own download, else from its source. Null: only the user can. */
export function again({ record: r }: Installed, items: Item[]): Target | null {
  // Files the user changed or built are not what the source offers, so they are not written over in passing.
  if (r.selfBuilt) return null;
  const t = { key: r.info.uid, name: r.info.name };
  // Palm up to 1.0.11 took this program for VISE itself.
  if (r.asset.startsWith("VISE-Manager")) return r.version ? { ...t, tag: r.version } : t;
  const kept = items.find((i) => i.state === "done" && i.info.uid === r.info.uid && i.version === r.version);
  if (kept) return { ...t, from: { download: kept.id } };
  // A file from a mod's page keeps the name it had there, so only a repository's file is asked for by name.
  return r.info.source === "file" || !r.version ? null : { ...t, tag: r.version, asset: r.info.repo ? r.asset : undefined };
}

class Cancelled extends Error {}

/** What the core says when its last look, right before the install, finds something to decide. Word for word as in app.rs. */
const DOUBT = "The check found a possible problem. Read it and confirm before installing.";

/** What the core says about a mod with a program in it, blocked or only saved. Word for word as in policy.rs. */
const PROGRAM = "This mod comes with a program (.exe), so Palm blocked it. Programs can harm your PC.";
const KEPT = "Palm saved this program, but never starts it. Programs can harm your PC.";

const alsoStopped = (why: string, names: string[]) => (names.length ? `${why.replace(/[.。]$/, "")}. ${t("Not installed because of this: {names}.", { names: names.join(", ") })}` : why);

const whatBlocked = async (t: Target): Promise<Blocked> =>
  (await api.blocked(t.key).catch(() => null)) ?? { file: t.name, inner: [], threat: null, version: null, from: "", sha256: null, published: false };

export function useInstaller(onInstalled: (name: string) => Promise<void>, fail: (text: string, failed: Failed) => void, fetchLoaders: () => boolean, doubt: (uid: string) => Word | null, kept: (name: string, program?: string) => void, reload: () => Promise<void>) {
  const [jobs, setJobs] = useState<Record<string, Job>>({});
  const [asks, setAsks] = useState<Ask[]>([]);
  /** Each install under way, with how it ends. */
  const running = useRef(new Map<string, Promise<boolean>>());
  /** Which other install each one waits for. */
  const waitsFor = useRef(new Map<string, { key: string; name: string }>());
  const waiting = useRef(new Map<string, { key: string; ok: () => void; no: (e: Error) => void }>());

  const set = useCallback((key: string, job: Job | null) => {
    setJobs(({ [key]: _, ...rest }) => (job ? { ...rest, [key]: job } : rest));
  }, []);

  /** Has the user taken this download off the list? A list sent before it was added may arrive late, so ask for the current one. */
  const checkGone = useCallback(async (id: string) => {
    const items = await api.downloads().catch(() => null);
    if (!items || items.some((x) => x.id === id)) return;
    const w = waiting.current.get(id);
    waiting.current.delete(id);
    w?.no(new Cancelled());
  }, []);

  /** Feed every change of the download list through here. */
  const onDownloads = useCallback(
    (items: Item[]) => {
      for (const [id, w] of waiting.current) {
        const i = items.find((x) => x.id === id);
        if (!i) {
          void checkGone(id);
          continue;
        }
        if (i.state !== "done" && i.state !== "failed") {
          set(w.key, { phase: "download", pct: i.size ? Math.min(1, i.received / i.size) : 0 });
          continue;
        }
        waiting.current.delete(id);
        if (i.state === "failed") w.no(new Error(i.error ?? t("The download failed")));
        else w.ok();
      }
    },
    [checkGone, set],
  );

  useEffect(() => {
    const off = listen<{ done: number; total: number }>("progress", (e) =>
      // Only one change runs at a time, so this always belongs to the mod being installed.
      setJobs((all) =>
        Object.fromEntries(
          Object.entries(all).map(([k, j]) => [k, j.phase === "install" ? { ...j, pct: e.payload.done / Math.max(1, e.payload.total) } : j]),
        ),
      ),
    );
    return () => void off.then((f) => f());
  }, []);

  const ask = useCallback(
    (a: Omit<Ask, "answer">) =>
      new Promise<Answer>((resolve) => {
        play("warn");
        const full: Ask = {
          ...a,
          answer: (x) => {
            setAsks((all) => all.filter((y) => y !== full));
            resolve(x);
          },
        };
        setAsks((all) => [...all, full]);
      }),
    [],
  );

  /** Download the mod and have it checked. When Windows Security blocks it, the user looks into it and may try again. */
  const fetchAndCheck = useCallback(
    async (t: Target): Promise<Review | null> => {
      let { from, tag } = t;
      for (;;) {
        try {
          if (!from) {
            const d = await api.download(t.key, tag, t.asset);
            if (!d.id) {
              set(t.key, { phase: "ask", pct: 1 });
              const a = await ask({ name: t.name, manual: d.manual ?? "", site: d.site, uid: t.key });
              if (a === "program") throw new Error(PROGRAM);
              if (!a || typeof a === "string" || !("path" in a)) return null;
              from = { page: { uid: t.key, path: a.path } };
            } else {
              const id = d.id;
              await new Promise<void>((ok, no) => {
                waiting.current.set(id, { key: t.key, ok, no });
                // It may have finished before anyone was listening.
                void api.downloads().then(onDownloads, no);
              });
              from = { download: id };
            }
          }
          set(t.key, { phase: "verify", pct: 1 });
          return await api.prepare(from);
        } catch (e) {
          const why = e instanceof Error ? e.message : String(e);
          if (why === KEPT && from) {
            const id = "download" in from ? from.download : "";
            const path = "page" in from ? from.page.path : (await api.downloads()).find((i) => i.id === id)?.path;
            kept(t.name);
            if (path) await api.reveal(path);
            return null;
          }
          if (why === PROGRAM) {
            const path = from && "file" in from ? from.file : undefined;
            set(t.key, { phase: "ask", pct: 1 });
            if ((await ask({ name: t.name, uid: t.key, program: { path } })) !== "go") return null;
            await api.allowProgram(t.key, path);
            await reload();
            set(t.key, { phase: "start", pct: 0 });
            // Palm removed its own download when it blocked the mod.
            if (from && "download" in from) from = undefined;
            continue;
          }
          if (e instanceof Cancelled || !why.startsWith("Windows Security")) throw e;
          const blocked = await whatBlocked(t);
          set(t.key, { phase: "ask", pct: 1 });
          if ((await ask({ name: t.name, uid: t.key, blocked })) !== "go") return null;
          set(t.key, { phase: "start", pct: 0 });
          // Windows removed Palm's download, so the same version is fetched again. A file of the user's own is only read again.
          if (!from || "download" in from) [from, tag] = [undefined, blocked.version ?? tag];
        }
      }
    },
    [ask, kept, onDownloads, reload, set],
  );

  const install = useCallback(
    async (t: Target, asked = false): Promise<boolean> => {
      if (running.current.has(t.key)) return false;
      let end!: (ok: boolean) => void;
      let ok = false;
      running.current.set(t.key, new Promise((r) => (end = r)));
      let token = "";
      try {
        set(t.key, { phase: "start", pct: 0 });
        // Once per install, before anything is downloaded. What a mod needs is fetched on the same yes.
        const word = asked ? null : doubt(t.key);
        if (word) {
          set(t.key, { phase: "ask", pct: 0 });
          if ((await ask({ name: t.name, uid: t.key, word })) !== "go") return false;
          set(t.key, { phase: "start", pct: 0 });
        }
        const got = await fetchAndCheck(t);
        if (!got) return false;
        let review = got;
        token = review.token;
        let accepted = false;
        const fetched = new Set<string>();
        for (;;) {
          while (review.report.verdict !== "green" && !accepted) {
            set(t.key, { phase: "ask", pct: 1 });
            // The loader this mod is missing. Each is fetched once, so a loader that does not settle it leads to the question.
            const fixes = review.report.findings.filter((f) => f.level === "block" || f.level === "warn").map((f) => f.fix);
            const need = fixes.includes("vise") ? "vise" : fixes.includes("vicehook") ? "vicehook" : "";
            const auto = need && fetchLoaders() && !fetched.has(need);
            if (auto) fetched.add(need);
            const a: Answer = auto ? (need === "vise" ? "vise" : { dep: VICEHOOK, name: "ViceHook" }) : await ask({ name: t.name, review });
            if (!a) return false;
            if (a === "vise" || (typeof a !== "string" && "dep" in a)) {
              const dep = a === "vise" ? { key: VISE, name: "VISE" } : { key: a.dep, name: a.name };
              // Two mods that need each other would wait forever, so the user is asked again.
              let last: string | undefined = dep.key;
              while (last && last !== t.key) last = waitsFor.current.get(last)?.key;
              if (last) continue;
              waitsFor.current.set(t.key, { key: dep.key, name: t.name });
              // Another mod may be getting it already: its end counts for this one too.
              const got = await (running.current.get(dep.key) ?? install(dep, true));
              waitsFor.current.delete(t.key);
              if (!got) return false;
              set(t.key, { phase: "verify", pct: 1 });
              review = await api.choose(token, review.plan.variant, "auto", review.plan.replaceGame);
            } else accepted = true;
          }
          set(t.key, { phase: "install", pct: 0 });
          try {
            await api.install(token, accepted);
            break;
          } catch (e) {
            if (String(e).startsWith("Windows Security")) {
              // Taken on its way into the game. What was unpacked is still there, so it goes on from here.
              set(t.key, { phase: "ask", pct: 1 });
              if ((await ask({ name: t.name, uid: t.key, blocked: await whatBlocked(t) })) !== "go") return false;
              continue;
            }
            if (accepted || String(e) !== DOUBT) throw e;
            // Another mod came in since the check, such as VISE with its menu. The user decides, as with any other finding.
            set(t.key, { phase: "verify", pct: 1 });
            review = await api.choose(token, review.plan.variant, "auto", review.plan.replaceGame);
          }
        }
        token = "";
        play("done");
        set(t.key, { phase: "done", pct: 1 });
        const { plan, targets, installed } = review;
        // A setup program has to run again for each version. Other programs only need the word once.
        const program = plan.alone ? targets.find((_, i) => /\.(exe|msi|msix|scr|com|pif)$/i.test(plan.files[i].rel)) : undefined;
        if (program && (!installed || /setup|install/i.test(program.split(/[\\/]/).pop()!))) kept(t.name, program);
        await onInstalled(t.name);
        await new Promise((r) => setTimeout(r, 1600));
        ok = true;
        return true;
      } catch (e) {
        if (!(e instanceof Cancelled)) {
          play("warn");
          const why = e instanceof Error ? e.message : String(e);
          // One message for all: Palm shows only the last three, and the reason must be among them.
          const stopped = [t.key];
          for (const key of stopped) for (const [k, w] of waitsFor.current) if (w.key === key) stopped.push(k);
          const names = stopped.slice(1).map((k) => waitsFor.current.get(k)!.name);
          fail(`${t.name}: ${alsoStopped(tr(why), names)}`, { uid: t.key, name: t.name, tag: t.tag, error: why });
        }
        return false;
      } finally {
        if (token) void api.discard(token);
        running.current.delete(t.key);
        set(t.key, null);
        end(ok);
      }
    },
    [ask, doubt, fail, fetchAndCheck, fetchLoaders, kept, onInstalled, set],
  );

  return { jobs, ask: asks[0] as Ask | undefined, install, onDownloads };
}
