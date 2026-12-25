import { useState } from "react";
import { FolderOpen, FolderSearch } from "lucide-react";
import { api, pickFolder, pickRunner, type Candidate } from "../api";
import { Button, useStore } from "../ui";
import logo from "../logo.svg";
import { t } from "../i18n";
import { Loaders } from "./Loaders";
import { isVodka } from "./Vodka";

function Pick({ title, text, value, found, searched, onPick, onBrowse }: {
  title: string;
  text: string;
  value: string | null;
  found: Candidate[];
  searched: boolean;
  onPick: (p: string) => void;
  onBrowse: () => void;
}) {
  return (
    <section className="panel">
      <h2>{title}</h2>
      <p className="soft">{text}</p>
      {found.map((c) => (
        <label key={c.path} className="choice">
          <input type="radio" name={title} checked={value === c.path} onChange={() => onPick(c.path)} />
          <span>
            <b className="path">{c.path}</b>
            <small>
              {isVodka(c.path) && `${t("Discontinued, used as a custom runner")} · `}
              {c.version ? t("Found through {how}, version {version}", { how: t(c.foundBy), version: c.version }) : t("Found through {how}", { how: t(c.foundBy) })}
            </small>
          </span>
        </label>
      ))}
      {value && !found.some((c) => c.path === value) && <p className="path">{value}</p>}
      {searched && !found.length && !value && <p className="soft">{t("Nothing found. Choose it yourself.")}</p>}
      <Button icon={<FolderOpen size={16} />} onClick={onBrowse}>
        {t("Browse")}
      </Button>
    </section>
  );
}

export function Setup() {
  const s = useStore();
  const [runner, setRunner] = useState(s.boot.settings.runnerExe);
  const [game, setGame] = useState(s.boot.settings.gameDir);
  const [found, setFound] = useState<{ games: Candidate[]; runners: Candidate[] } | null>(null);
  const [busy, setBusy] = useState(false);
  const [step, setStep] = useState(1);

  const search = async () => {
    setBusy(true);
    await s.attempt(async () => {
      const f = await api.findFolders();
      // Vodka is discontinued: still there to choose, after the others and never chosen by itself.
      const ours = f.runners.filter((r) => !isVodka(r.path));
      setFound({ ...f, runners: [...ours, ...f.runners.filter((r) => isVodka(r.path))] });
      // Several installs can exist, so only a single match is chosen for the user.
      if (!runner && ours.length === 1) setRunner(ours[0].path);
      if (!game && f.games.length === 1) setGame(f.games[0].path);
    });
    setBusy(false);
  };
  const save = async (onboarded: boolean) => {
    const ok = await s.attempt(async () => s.setBoot(await api.saveSettings({ ...s.boot.settings, runnerExe: runner, gameDir: game, onboarded })));
    if (ok) await s.reload();
    return ok;
  };
  // With a runner chosen, its loaders come next; without one there is nothing to install them into.
  const finish = async () => {
    if (!runner) return void save(true);
    if (await save(false)) setStep(2);
  };

  if (step === 2)
    return (
      <div className="setup">
        <div className="intro">
          <img src={logo} alt="" width={92} height={92} />
          <h1>{t("Foundations")}</h1>
          <p>{t("Most mods run on VISE or ViceHook. Palm shows what your runner already has and installs what is missing. You can skip this and do it later in Settings.")}</p>
        </div>
        <div className="steps">
          <section className="panel">
            <h2>{s.boot.runner ? t("Foundations in {name}", { name: s.boot.runner.name }) : t("Foundations")}</h2>
            <Loaders />
          </section>
          <div className="row end">
            <Button onClick={() => setStep(1)}>{t("Back")}</Button>
            <Button kind="main" disabled={Object.keys(s.jobs).length > 0} onClick={() => void save(true)}>
              {t("Start using Palm")}
            </Button>
          </div>
        </div>
      </div>
    );

  return (
    <div className="setup">
      <div className="intro">
        <img src={logo} alt="" width={92} height={92} />
        <h1>{t("Welcome to Palm")}</h1>
        <p>{t("Palm doesn't include or download GTA VI. Supply your own game files, then set your folders so Palm knows where to install mods.")}</p>
        <Button icon={<FolderSearch size={16} />} busy={busy} onClick={search}>
          {busy ? t("Searching your drives") : t("Find my folders")}
        </Button>
      </div>
      <div className="steps">
        <Pick
          title={t("Runner")}
          text={t("Mods are installed here. Choose Shadder's engine\\shadder-v11-engine.exe, larp-launcher.exe of larp-more-better (LMB), or Suspect's launcher. You can add others later under Runners.")}
          value={runner}
          searched={!!found}
          found={found?.runners ?? []}
          onPick={setRunner}
          onBrowse={() => void pickRunner().then((p) => p && setRunner(p))}
        />
        <Pick
          title={t("Game folder")}
          text={t("Shows Palm your game version. Changed only when you let a mod replace game files.")}
          value={game}
          searched={!!found}
          found={found?.games ?? []}
          onPick={setGame}
          onBrowse={() => void pickFolder(t("Choose your GTA VI folder")).then((p) => p && setGame(p))}
        />
        <div className="row end">
          {!runner && <span className="soft">{t("You can browse mods without a runner, but not install them.")}</span>}
          <Button kind="main" onClick={finish}>
            {runner ? t("Next: foundations") : t("Skip for now")}
          </Button>
        </div>
      </div>
    </div>
  );
}
