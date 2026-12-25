// "Inbox": the reports and ideas sent from this PC, and a short chat with Palm's developer about each.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowLeft, Inbox as Tray, Lock, RotateCcw, Send } from "lucide-react";
import { ago, api, unread, type Chat, type Mail } from "../api";
import { Button, Modal } from "../ui";
import { en, t, tr } from "../i18n";

const STATUS: Record<string, string> = {
  new: en("Received"),
  investigating: en("Being looked into"),
  fixing: en("Fix in progress"),
  resolved: en("Resolved"),
  fixed: en("Fixed"),
  unresolved: en("Not solved"),
  closed: en("Closed"),
};
/** The developer ended it: still there to read, but the user can only ask to open it again. */
const over = (c?: Chat) => !!c && ["resolved", "fixed", "unresolved", "closed"].includes(c.status);
const status = (c: Chat) => (["resolved", "fixed"].includes(c.status) && c.fixedIn ? t("Fixed in Palm {version}", { version: c.fixedIn }) : t(STATUS[c.status] ?? c.status));

/** Once, for who sent something before Palm had an inbox: points at its button in the side bar. */
export function InboxGuide({ onOpen, onClose }: { onOpen: () => void; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [at, setAt] = useState<DOMRect | null>(null);
  useLayoutEffect(() => {
    const button = document.querySelector<HTMLElement>("[data-inbox]");
    button?.scrollIntoView({ block: "nearest" });
    const look = () => setAt(button?.getBoundingClientRect() ?? null);
    look();
    ref.current!.showModal();
    ref.current!.querySelector<HTMLElement>(".btn.main")?.focus();
    window.addEventListener("resize", look);
    return () => window.removeEventListener("resize", look);
  }, []);
  return (
    <dialog
      ref={ref}
      className="guide"
      aria-labelledby="guide-title"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      {at && <div className="guide-hole" style={{ left: at.left - 4, top: at.top - 4, width: at.width + 8, height: at.height + 8 }} />}
      {/* Beside the button, its lower edge level with it: the button sits low in the side bar. */}
      <div className="guide-tip" style={at ? { left: at.right + 18, bottom: Math.max(12, innerHeight - at.bottom - 8) } : undefined}>
        <h2 id="guide-title">{t("Your reports have an inbox now")}</h2>
        <p>{t("You sent a report or an idea before. Here you see how it stands, read answers from Palm's developer, and write back.")}</p>
        <div className="row end">
          <Button onClick={onClose}>{t("Got it")}</Button>
          <Button kind="main" icon={<Tray size={15} />} onClick={onOpen}>
            {t("Open inbox")}
          </Button>
        </div>
      </div>
    </dialog>
  );
}

export function Inbox({ mail, guide, onMail, reload, onClose }: { mail: Mail; /** Opened from the guide: say what to do here. */ guide: boolean; onMail: (chat: Chat) => void; reload: () => void; onClose: () => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const end = useRef<HTMLDivElement>(null);
  const chat = mail.chats.find((c) => c.key === open);
  const sent = mail.sent.find((r) => r.key === open);
  const last = chat?.messages.at(-1)?.n;
  const waiting = chat ? unread(chat) : 0;
  const ended = over(chat);
  const writes = !ended || (asking && !chat!.reopen);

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
      onMail(await (ended ? api.reportReopen : api.reportAnswer)(open!, text));
      setText("");
      setAsking(false);
    } catch (e) {
      setError(String(e));
      reload();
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
        dirty={writes && !!text.trim()}
        foot={
          <>
            <Button icon={<ArrowLeft size={15} />} disabled={busy || (writes && !!text.trim())} onClick={() => (setOpen(null), setText(""), setAsking(false), setError(""))}>
              {t("Back")}
            </Button>
            {ended && writes && (
              <Button disabled={busy} onClick={() => (setAsking(false), setText(""), setError(""))}>
                {t("Cancel")}
              </Button>
            )}
            {writes ? (
              <Button kind="main" icon={<Send size={15} />} busy={busy} disabled={!chat || !text.trim()} onClick={() => void send()}>
                {ended ? t("Send request") : t("Send")}
              </Button>
            ) : (
              !chat!.reopen && (
                <Button icon={<RotateCcw size={15} />} onClick={() => setAsking(true)}>
                  {t("Ask to reopen")}
                </Button>
              )
            )}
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
                {m.dev ? t("Palm's developer") : t("You")} · {m.reopen && `${t("Asked to reopen")} · `}
                {ago(m.at)}
                {!m.dev && ` · ${m.seen ? t("Read") : t("Not read yet")}`}
              </small>
            </li>
          ))}
        </ul>
        {chat && !ended && !chat.messages.length && <p className="soft">{t("No answer yet. It will appear here.")}</p>}
        <div ref={end} />
        {ended && (
          <p className="report-safe">
            <Lock size={20} aria-hidden />
            <span>
              <b>{status(chat!)}</b>
              <br />
              {chat!.reopen
                ? t("You asked to reopen this report. The answer will appear here.")
                : t("This report is closed. You can still read it here. If the problem is not solved, ask to reopen it.")}
            </span>
          </p>
        )}
        {writes && (
          <label className="field">
            {ended ? t("Why should it be reopened?") : t("Your message")}
            <textarea key={String(ended)} autoFocus={ended} data-focus rows={3} maxLength={2000} value={text} disabled={busy || !chat} onChange={(e) => setText(e.target.value)} />
          </label>
        )}
        {error && <p className="bad-text" role="alert">{tr(error)}</p>}
      </Modal>
    );

  return (
    <Modal key="list" glass title={t("Inbox")} onClose={onClose} foot={<Button onClick={onClose}>{t("Close")}</Button>}>
      {guide ? (
        <p className="report-safe">
          <Tray size={20} aria-hidden />
          <span>{t("Choose a report to read the answers and write back. A number on Inbox in the side bar means there is a new answer.")}</span>
        </p>
      ) : (
        <p className="soft">{t("Your reports and ideas, and the answers to them.")}</p>
      )}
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
                  {c?.reopen && ` · ${t("Asked to reopen")}`}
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
