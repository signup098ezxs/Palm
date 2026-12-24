import { useState } from "react";
import { Copy } from "lucide-react";
import { Button, Modal, Tabs, useStore } from "../ui";
import { t, tn } from "../i18n";

const tidy = (u: string) =>
  u
    .toLowerCase()
    .replace(/[).,;]+$/, "")
    .replace(/\/+$/, "")
    .replace(/\.git$/, "");

/** A plain text list of mods: names and links, nothing about this PC. */
export function Share({ onClose }: { onClose: () => void }) {
  const s = useStore();
  const [view, setView] = useState("mine");
  const [text, setText] = useState("");
  const linked = s.installed.map((i) => i.record).filter((r) => r.info.repoUrl || r.info.page);
  const mine = [t("Palm mod list"), ...linked.map((r) => [r.info.name, r.version, r.info.repoUrl || r.info.page].filter(Boolean).join("  "))].join("\n");

  const links = [...new Set((text.match(/https:\/\/\S+/g) ?? []).map(tidy))];
  const found = links.map((l) => s.catalogue?.mods.find((m) => [m.repoUrl, m.page].some((u) => u && tidy(u) === l)));
  const known = [...new Map(found.flatMap((m) => (m ? [[m.uid, m] as const] : []))).values()];
  const unknown = links.filter((_, i) => !found[i]);
  const fresh = known.filter((m) => !s.installed.some((i) => i.record.info.uid === m.uid) && !s.jobs[m.uid]);

  return (
    <Modal
      title={t("Share a mod list")}
      onClose={onClose}
      dirty={!!text}
      foot={
        view === "mine" ? (
          <Button
            kind="main"
            icon={<Copy size={15} />}
            disabled={!linked.length}
            onClick={() => void s.attempt(() => navigator.clipboard.writeText(mine), t("Mod list copied"))}
          >
            {t("Copy list")}
          </Button>
        ) : (
          <Button
            kind="main"
            disabled={!fresh.length || !s.boot.runner || s.boot.runner.running}
            onClick={() => {
              fresh.forEach((m) => s.install({ key: m.uid, name: m.name }));
              onClose();
            }}
          >
            {fresh.length ? tn(fresh.length, "Install 1 mod", "Install {n} mods") : t("Install mods")}
          </Button>
        )
      }
    >
      <Tabs
        label={t("Mod list")}
        value={view}
        onChange={setView}
        items={[
          ["mine", t("My list")],
          ["paste", t("Use a list")],
        ]}
      />
      {view === "mine" ? (
        <>
          <pre className="log listing">{linked.length ? mine : t("No installed mod has a link to share.")}</pre>
          {linked.length < s.installed.length && (
            <p className="soft">{t("Left out, because Palm has no link for them: {n}.", { n: s.installed.length - linked.length })}</p>
          )}
        </>
      ) : (
        <>
          <textarea
            className="edit small"
            spellCheck={false}
            autoFocus
            aria-label={t("Mod list")}
            placeholder={t("Paste a list someone sent you")}
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
          {links.length > 0 && (
            <p>
              {fresh.length ? t("To install: {list}.", { list: fresh.map((m) => m.name).join(", ") }) : t("Nothing new to install.")}
              {known.length > fresh.length && ` ${t("Already here: {n}.", { n: known.length - fresh.length })}`}
            </p>
          )}
          {unknown.length > 0 && (
            <div>
              <p className="soft">{t("Not in Discover, so Palm skips these:")}</p>
              <ul className="paths">
                {unknown.map((u) => (
                  <li key={u}>{u}</li>
                ))}
              </ul>
            </div>
          )}
          <p className="soft">{t("Palm installs the newest version of each mod, with the same checks as always.")}</p>
        </>
      )}
    </Modal>
  );
}
