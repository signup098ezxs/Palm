import { FolderCheck, Info, Layers, Save, TriangleAlert } from "lucide-react";
import { Button, Modal } from "../ui";
import { t } from "../i18n";

export const isVodka = (exe: string) => /[\\/]vodka[^\\/]*\.exe$/i.test(exe);

/** Vodka's end and what still works, in one place under Runners. */
export const VodkaNote = () => (
  <div className="note vodka-note">
    <p>
      <Info size={16} aria-hidden /> <b>{t("Vodka has been discontinued.")}</b> {t("Palm no longer officially maintains its support for it.")}{" "}
      {t("You can still use a copy you have, also offline, as a custom runner: press Set up beside Custom folder and choose the folder that holds vodka.exe. Your saves, backups and mods stay.")}
    </p>
  </div>
);

/** Shown once to everyone, until the button is pressed. */
export const VodkaWarning = ({ onClose }: { onClose: () => void }) => (
  <Modal
    wide
    locked
    title={t("Important")}
    onClose={onClose}
    foot={
      <Button kind="main" data-focus onClick={onClose}>
        {t("I understand")}
      </Button>
    }
  >
    <div className="unsafe giant">
      <div className="unsafe-top">
        <i aria-hidden />
        <TriangleAlert size={92} strokeWidth={1.6} aria-hidden />
        <strong>{t("Vodka has been discontinued")}</strong>
        <p>{t("Palm no longer officially maintains its support for it.")}</p>
        <p>{t("Your saves and other existing Vodka data are still supported.")}</p>
      </div>
      <ul>
        <li>
          <Save size={26} aria-hidden />
          <b>{t("Your saves are still supported")}</b>
          <span>{t("Saves and backups you manage with Vodka stay in Palm. Nothing is deleted.")}</span>
        </li>
        <li>
          <Layers size={26} aria-hidden />
          <b>{t("So is your other Vodka data")}</b>
          <span>{t("Is Vodka already set up in Palm? Then its mods and settings stay, and you can keep using it.")}</span>
        </li>
        <li>
          <FolderCheck size={26} aria-hidden />
          <b>{t("Offline copies still work")}</b>
          <span>{t("Add yours as a custom runner: under Runners, press Set up beside Custom folder and choose the folder that holds vodka.exe.")}</span>
        </li>
      </ul>
      <p>{t("This works for as long as Palm finds Vodka on this PC. To move on, copy your saves to another runner under Runners, Saves.")}</p>
    </div>
  </Modal>
);
