// "Inbox": the reports and ideas sent from this PC, and a short chat with Palm's developer about each.
import { useEffect, useRef, useState } from "react";
import { ArrowLeft, Send } from "lucide-react";
import { ago, api, unread, type Chat, type Mail } from "../api";
import { Button, Modal } from "../ui";
import { en, t, tr } from "../i18n";

const STATUS: Record<string, string> = {
  new: en("Received"),
  investigating: en("Being looked into"),
  fixing: en("Fix in progress"),
  resolved: en("Done"),
  closed: en("Closed"),
};
const status = (c: Chat) => (c.status === "resolved" && c.fixedIn ? t("Done in Palm {version}", { version: c.fixedIn }) : t(STATUS[c.status] ?? c.status));

export function Inbox({ mail, onMail, reload, onClose }: { mail: Mail; onMail: (chat: Chat) => void; reload: () => void; onClose: () => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const end = useRef<HTMLDivElement>(null);
  const chat = mail.chats.find((c) => c.key === open);
  const sent = mail.sent.find((r) => r.key === open);
  const last = chat?.messages.at(-1)?.n;
  const waiting = chat ? unread(chat) : 0;

  // While it is open, an answer shows up without a click.
  useEffect(() => {
    reload();
    const timer = setInterval(reload, 30_000);
    return () => clearInterval(timer);
  }, [reload]);
  // Newer WebViews return a promise from it, which React would take for the clean-up.
  useEffect(() => void end.current?.scrollIntoView({ block: "nearest" }), [open, last]);
  // Only what is in front of the user counts as read.
  useEffect(() => {
    if (!open || !waiting || !last) return;
    const read = () => void api.reportSeen(open, last).then(onMail, () => {});
    if (document.hasFocus()) return read();
    window.addEventListener("focus", read, { once: true });
    return () => window.removeEventListener("focus", read);
  }, [open, waiting, last, onMail]);

  const send = async () => {
    setBusy(true);
    setError("");
    try {
      onMail(await api.reportAnswer(open!, text));
      setText("");
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  };
  const offline = mail.error && <p className="bad-text" role="alert">{tr(mail.error)}</p>;

  if (sent)
    return (
      <Modal
        key={open}
        glass
        title={sent.title}
        onClose={onClose}
        locked={busy}
        dirty={!!text.trim()}
        foot={
          <>
            <Button icon={<ArrowLeft size={15} />} disabled={busy || !!text.trim()} onClick={() => (setOpen(null), setError(""))}>
              {t("Back")}
            </Button>
            <Button kind="main" icon={<Send size={15} />} busy={busy} disabled={!chat || !text.trim()} onClick={() => void send()}>
              {t("Send")}
            </Button>
          </>
        }
      >
        <p className="soft">
          <span className="log">{sent.id}</span> · {ago(sent.at)}
          {chat && ` · ${status(chat)}`}
        </p>
        {offline}
        <ul className="chat" aria-live="polite" aria-label={t("Messages")}>
          {chat?.messages.map((m) => (
            <li key={m.n} className={m.dev ? "" : "own"}>
              <p>{m.text}</p>
              <small>
                {m.dev ? t("Palm's developer") : t("You")} · {ago(m.at)}
                {!m.dev && ` · ${m.seen ? t("Read") : t("Not read yet")}`}
              </small>
            </li>
          ))}
        </ul>
        {chat && !chat.messages.length && <p className="soft">{t("No answer yet. It will appear here.")}</p>}
        <div ref={end} />
        <label className="field">
          {t("Your message")}
          <textarea data-focus rows={3} maxLength={2000} value={text} disabled={busy || !chat} onChange={(e) => setText(e.target.value)} />
        </label>
        {error && <p className="bad-text" role="alert">{tr(error)}</p>}
      </Modal>
    );

  return (
    <Modal key="list" glass title={t("Inbox")} onClose={onClose} foot={<Button onClick={onClose}>{t("Close")}</Button>}>
      <p className="soft">{t("Your reports and ideas, and the answers to them.")}</p>
      {offline}
      <ul className="mail">
        {mail.sent.map((r) => {
          const c = mail.chats.find((x) => x.key === r.key);
          const n = c ? unread(c) : 0;
          const own = c?.messages.at(-1);
          return (
            <li key={r.key}>
              <button type="button" onClick={() => setOpen(r.key)}>
                <b>{r.title}</b>
                <small>
                  {ago(r.at)}
                  {c && ` · ${status(c)}`}
                  {own && !own.dev && ` · ${own.seen ? t("Your message was read") : t("Your message was not read yet")}`}
                </small>
                {!!n && <i>{t("New answer")}</i>}
              </button>
            </li>
          );
        })}
      </ul>
    </Modal>
  );
}
