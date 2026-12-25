// A ready request for an AI assistant when an install runs into problems. Nothing is sent:
// the user copies the text and pastes it wherever they like.
import { useEffect, useState } from "react";
import { Copy } from "lucide-react";
import { api, SOURCES, versionText, type AiContext, type Boot, type Finding } from "../api";
import { Button, Modal, useStore } from "../ui";
import { t, tr } from "../i18n";

/** What the user tried, and what went wrong. */
export type AiCase = {
  tried: string;
  mod?: { name: string; version?: string | null; source?: string; page?: string };
  error?: string;
  findings?: Finding[];
};

function request(c: AiCase, ctx: AiContext, boot: Boot) {
  const out = [t("I use Palm, a mod manager for GTA VI on PC runners such as Shadder. Something went wrong. Please help me understand why and what I can do.")];
  out.push("", `## ${t("What I tried")}`, c.tried);
  if (c.mod) {
    out.push("", `## ${t("The mod")}`, `- ${t("Name")}: ${c.mod.name}`);
    if (c.mod.version) out.push(`- ${t("Version")}: ${c.mod.version}`);
    if (c.mod.source) out.push(`- ${t("Source")}: ${t(SOURCES[c.mod.source] ?? c.mod.source)}`);
    if (c.mod.page) out.push(`- ${t("Page")}: ${c.mod.page}`);
  }
  if (c.error) out.push("", `## ${t("The error")}`, tr(c.error));
  if (c.findings?.length) {
    out.push("", `## ${t("What Palm's check found")}`);
    for (const f of c.findings) {
      out.push(`- ${f.level === "block" ? t("Conflict") : t("Possible problem")}: ${tr(f.title)}. ${tr(f.detail)}${f.mods.length ? ` (${f.mods.join(", ")})` : ""}`);
      if (f.advice) out.push(`  ${t("What to do:")} ${tr(f.advice)}`);
    }
  }
  out.push("", `## ${t("My setup")}`, `- Palm ${versionText(boot)}`);
  if (boot.runner) out.push(`- ${t("Runner")}: ${boot.runner.name} ${boot.runner.version ?? t("unknown")}`);
  out.push(`- ${t("Game version")}: ${boot.gameBuild ?? t("unknown")}`);
  out.push("", t("Palm's diagnostics, with my installed mods:"), "```", ctx.diagnostics.trim(), "```");
  if (ctx.log.length) out.push("", t("Palm's last log lines:"), "```", ...ctx.log.slice(-25), "```");
  return out.join("\n");
}

export function AskAi({ c, onClose }: { c: AiCase; onClose: () => void }) {
  const s = useStore();
  const [ctx, setCtx] = useState<AiContext | null>(null);
  useEffect(() => void api.aiContext().then(setCtx, () => setCtx({ diagnostics: "", log: [], problems: [] })), []);
  const text = ctx ? request(c, ctx, s.boot) : "";
  return (
    <Modal
      wide
      title={t("Ask an AI for help")}
      onClose={onClose}
      foot={
        <>
          <Button onClick={onClose}>{t("Close")}</Button>
          <Button kind="main" icon={<Copy size={15} />} disabled={!ctx} onClick={() => void s.attempt(() => navigator.clipboard.writeText(text), t("Copied"))}>
            {t("Copy")}
          </Button>
        </>
      }
    >
      <p>{t("Copy this request and paste it into an AI assistant. It says what went wrong, describes your setup and adds Palm's last log lines.")}</p>
      <p className="soft">{t("Palm sends nothing anywhere: the text leaves your PC only if you paste it somewhere.")}</p>
      <pre className="log snippet" tabIndex={0} aria-label={t("Request for an AI assistant")}>
        {text}
      </pre>
    </Modal>
  );
}
