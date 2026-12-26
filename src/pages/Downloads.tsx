import { FolderOpen, Pause, Play, RotateCcw, X } from "lucide-react";
import { ago, api, size, type Item } from "../api";
import { Art, Button, Empty, Head, Tabs, useStore } from "../ui";
import { t, tr } from "../i18n";

function left(i: Item) {
  if (!i.speed || !i.size) return "";
  const s = Math.ceil((i.size - i.received) / i.speed);
  return s < 60 ? `, ${t("{n} s left", { n: s })}` : `, ${t("{n} min left", { n: Math.ceil(s / 60) })}`;
}

function Row({ i }: { i: Item }) {
  const s = useStore();
  const act = (a: "start" | "pause" | "cancel") => void s.attempt(() => api.downloadAction(i.id, a));
  const pct = i.size ? Math.min(100, (i.received / i.size) * 100) : 0;
  const done = i.state === "done";
  const here = s.installed.some((m) => m.record.info.uid === i.info.uid && m.record.version === i.version);
  const status = {
    queued: t("Waiting for its turn"),
    active: `${t("{got} of {all}", { got: size(i.received), all: i.size ? size(i.size) : t("unknown size") })}, ${size(i.speed)}/s${left(i)}`,
    paused: t("Paused at {got} of {all}", { got: size(i.received), all: size(i.size) }),
    done: `${size(i.size)}, ${ago(i.added)}${i.sha256 ? `, ${t("checksum matched")}` : ""}`,
    failed: i.error ? tr(i.error) : t("Failed"),
  }[i.state];
  return (
    <li className="mod">
      <div className="line">
        <Art mod={i.info} size="row" />
        <div className="who">
          <b>
            {i.info.name} {i.version}
          </b>
          <small className="path">{i.file}</small>
          {!done && i.state !== "failed" && <progress max={100} value={pct} aria-label={t("{name} download", { name: i.info.name })} />}
          <small className={i.state === "failed" ? "bad-text" : ""}>{status}</small>
        </div>
        {i.state === "active" && (
          <Button icon={<Pause size={15} />} onClick={() => act("pause")}>
            {t("Pause")}
          </Button>
        )}
        {i.state === "paused" && (
          <Button icon={<Play size={15} />} onClick={() => act("start")}>
            {t("Resume")}
          </Button>
        )}
        {i.state === "failed" && i.error?.startsWith("Windows Security") && (
          // Installing again brings the window where the user can allow the file.
          <Button onClick={() => void s.attempt(() => api.openProtectionHistory())}>{t("Open Protection history")}</Button>
        )}
        {i.state === "failed" && !i.error?.startsWith("Windows Security") && (
          <Button kind="quiet" onClick={() => s.report({ category: "download", title: t("{name} could not be downloaded", { name: i.info.name }), error: i.error ?? "" })}>
            {t("Report this problem")}
          </Button>
        )}
        {i.state === "failed" && (
          <Button icon={<RotateCcw size={15} />} onClick={() => act("start")}>
            {t("Retry")}
          </Button>
        )}
        {done && (
          <>
            <Button
              kind={here ? "plain" : "main"}
              disabled={!!s.jobs[i.info.uid] || !s.boot.runner}
              onClick={() => s.install({ key: i.info.uid, name: i.info.name, from: { download: i.id } })}>
              {here ? t("Reinstall") : t("Install")}
            </Button>
            <Button icon={<FolderOpen size={15} />} onClick={() => void s.attempt(() => api.reveal(i.path))}>
              {t("Show file")}
            </Button>
          </>
        )}
        <button
          type="button"
          className="icon"
          aria-label={done ? t("Remove from list: {name}", { name: i.info.name }) : t("Cancel: {name}", { name: i.info.name })}
          title={done ? t("Remove from list. The file stays.") : t("Cancel and delete what was downloaded")}
          onClick={() => act("cancel")}
        >
          <X size={17} />
        </button>
      </div>
    </li>
  );
}

export function Downloads() {
  const s = useStore();
  const view = s.views.downloads ?? "all";
  const parts: [id: string, name: string, list: Item[]][] = [
    ["active", t("In progress"), s.items.filter((i) => i.state !== "done" && i.state !== "failed")],
    ["failed", t("Failed"), s.items.filter((i) => i.state === "failed")],
    ["done", t("Finished"), s.items.filter((i) => i.state === "done")],
  ];
  const [active, failed, done] = parts.map((p) => p[2]);
  const going = active.filter((i) => i.state !== "paused");
  const paused = active.filter((i) => i.state === "paused");
  const shown = parts.filter(([id, , list]) => list.length && (view === "all" || view === id));
  const each = (list: Item[], a: "start" | "pause") => void s.attempt(() => Promise.all(list.map((i) => api.downloadAction(i.id, a))));
  return (
    <>
      <Head title={t("Downloads")}>
        {going.length > 1 && (
          <Button icon={<Pause size={15} />} onClick={() => each(going, "pause")}>
            {t("Pause all")}
          </Button>
        )}
        {paused.length > 1 && (
          <Button icon={<Play size={15} />} onClick={() => each(paused, "start")}>
            {t("Resume all")}
          </Button>
        )}
        {failed.length > 1 && (
          <Button icon={<RotateCcw size={15} />} onClick={() => each(failed, "start")}>
            {t("Retry all")}
          </Button>
        )}
        {done.length > 0 && <Button onClick={() => void s.attempt(() => api.downloadAction("", "clear"))}>{t("Clear finished")}</Button>}
        <Button icon={<FolderOpen size={16} />} onClick={() => void s.attempt(() => api.reveal(s.boot.settings.downloadDir))}>
          {t("Open folder")}
        </Button>
      </Head>
      <Tabs
        label={t("Show")}
        value={view}
        onChange={(v) => s.setView("downloads", v)}
        items={[["all", t("All"), s.items.length], ...parts.map(([id, name, list]) => [id, name, list.length] as [string, string, number])]}
      />
      {!s.items.length ? (
        <Empty title={t("No downloads")} text={t("Anything Palm downloads shows up here.")}>
          <Button kind="main" onClick={() => s.go("discover")}>
            {t("Discover mods")}
          </Button>
        </Empty>
      ) : (
        !shown.length && <Empty title={t("Nothing here")} text={t("No download is in this state.")} />
      )}
      {shown.map(([id, name, list]) => (
        <section key={id}>
          {view === "all" && <h2>{name}</h2>}
          <ul className="mods">
            {list.map((i) => (
              <Row key={i.id} i={i} />
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}