// "Suggest a feature": one short form. It goes to the same inbox as a problem report, without logs or lists.
import { useState } from "react";
import { Check, Send } from "lucide-react";
import { api, type Sent } from "../api";
import { Button, Modal } from "../ui";
import { t, tr } from "../i18n";

export function Suggest({ onClose }: { onClose: () => void }) {
  // One key for the whole form, so an idea sent twice is stored once.
  const [key] = useState(() => crypto.randomUUID());
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [sent, setSent] = useState<Sent | null>(null);

  const send = async () => {
    setBusy(true);
    setError("");
    try {
      setSent(await api.reportSend(await api.reportMake({ key, title, category: "idea", description, steps: "", expected: "", actual: "", frequency: "once", error: "" }, [])));
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  };

  if (sent)
    return (
      <Modal key="sent" title={t("Suggest a feature")} onClose={onClose} glass foot={<Button kind="main" onClick={onClose}>{t("Done")}</Button>}>
        <div className="report-done" role="status">
          <Check size={34} aria-hidden />
          <h3>{t("Thank you. Your idea was sent.")}</h3>
          <p>
            {t("Its number is")} <b className="log">{sent.id}</b>
          </p>
          <p className="soft">{t("An answer appears in Inbox, in the side bar.")}</p>
        </div>
      </Modal>
    );

  return (
    <Modal
      key="write"
      glass
      title={t("Suggest a feature")}
      onClose={onClose}
      locked={busy}
      foot={
        <>
          <Button disabled={busy} onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="main" icon={<Send size={15} />} busy={busy} disabled={!title.trim()} onClick={() => void send()}>
            {t("Send idea")}
          </Button>
        </>
      }
    >
      <p className="soft">{t("What would make Palm better? Only Palm's developer reads it.")}</p>
      <label className="field">
        {t("What is your idea?")}
        <input data-focus maxLength={140} value={title} placeholder={t("In one sentence")} disabled={busy} onChange={(e) => setTitle(e.target.value)} />
      </label>
      <label className="field">
        {t("How would it work, and what would it help with? (optional)")}
        <textarea rows={5} maxLength={4000} value={description} disabled={busy} onChange={(e) => setDescription(e.target.value)} />
      </label>
      <p className="soft">{t("Palm sends this text and the versions of Palm, Windows and your runner. No logs, no list of mods.")}</p>
      {error && <p className="bad-text" role="alert">{tr(error)}</p>}
    </Modal>
  );
}
