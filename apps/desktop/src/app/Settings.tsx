import { ArrowCounterClockwise, DownloadSimple, FolderOpen, Trash, UploadSimple } from "@phosphor-icons/react";
import { type ReactNode, useEffect, useState } from "react";
import mark from "@/assets/mark.svg";
import { bytes } from "@/lib/format";
import { t } from "@/lib/i18n";
import { call, ipc } from "@/lib/ipc";
import type { Settings as Config } from "@/lib/types";
import { Button, Callout, IconButton, Segmented, Select, Switch } from "@/ui";
import { openPath } from "@/workbench/FileTable";
import { checkFfmpeg, FfmpegPrompt } from "@/workbench/ffmpeg";
import { OutputPicker } from "@/workbench/OutputBar";
import { COMMANDS, comboOf, rawKey, showCombo } from "./commands";
import { start, toast, toastError, updateSettings, useApp } from "./store";

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="set-section">
      <h2>{title}</h2>
      <div className="set-rows">{children}</div>
    </section>
  );
}

function Row({ label, hint, children, id }: { label: string; hint?: string; children?: ReactNode; id?: string }) {
  return (
    <div className="set-row">
      <div className="set-label">
        <span id={id}>{label}</span>
        {hint && <span className="field-hint">{hint}</span>}
      </div>
      <div className="set-control">{children}</div>
    </div>
  );
}

function Toggle({ name, label, hint }: { name: "tray" | "read_clipboard" | "history"; label: string; hint?: string }) {
  const value = useApp((s) => s.settings[name]);
  return (
    <Row label={label} hint={hint} id={`set-${name}`}>
      <Switch
        checked={value}
        labelledBy={`set-${name}`}
        onChange={(v) => updateSettings({ [name]: v } as Partial<Config>)}
      />
    </Row>
  );
}

/** Press the keys you want. Esc gives up, Backspace removes the shortcut. */
function KeyInput({ value, onChange, label }: { value: string; onChange: (combo: string) => void; label: string }) {
  const [listening, setListening] = useState(false);
  useEffect(() => {
    if (!listening) return;
    const down = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === "Escape") return setListening(false);
      if (e.key === "Backspace") {
        onChange("");
        return setListening(false);
      }
      const combo = comboOf(e);
      // Without a modifier it would fire while typing.
      if (!combo || (!/^(Ctrl|Alt|Super)\+/.test(combo) && !/^F\d+$/.test(combo))) return;
      onChange(combo);
      setListening(false);
    };
    addEventListener("keydown", down, true);
    return () => removeEventListener("keydown", down, true);
  }, [listening, onChange]);
  return (
    <button
      type="button"
      className="key-input"
      data-listening={listening || undefined}
      aria-label={`${label}: ${showCombo(value) || t("ui.no_shortcut")}`}
      onClick={() => setListening(true)}
      onBlur={() => setListening(false)}
    >
      {listening ? (
        <span className="faint">{t("ui.press_keys")}</span>
      ) : value ? (
        <kbd>{showCombo(value)}</kbd>
      ) : (
        <span className="faint">{t("ui.no_shortcut")}</span>
      )}
    </button>
  );
}

function Shortcuts() {
  const { keys, shortcut } = useApp((s) => s.settings);
  const set = (id: string, combo: string) => {
    const taken = combo && COMMANDS.find((c) => c.id !== id && rawKey(c.id) === combo);
    if (taken) return toast(t("ui.shortcut_taken", { name: t(`cmd.${taken.id}`) }), { tone: "err" });
    const next = { ...keys, [id]: combo };
    if (combo === COMMANDS.find((c) => c.id === id)?.key) delete next[id];
    void updateSettings({ keys: next });
  };
  return (
    <Section title={t("ui.shortcuts")}>
      <Row label={t("ui.global_shortcut")} hint={t("ui.global_shortcut_hint")}>
        <KeyInput label={t("ui.global_shortcut")} value={shortcut} onChange={(c) => updateSettings({ shortcut: c })} />
      </Row>
      {COMMANDS.map((c) => (
        <Row key={c.id} label={t(`cmd.${c.id}`)}>
          {c.id in keys && (
            <IconButton
              small
              label={t("ui.reset")}
              icon={<ArrowCounterClockwise size={13} />}
              onClick={() => set(c.id, c.key)}
            />
          )}
          <KeyInput label={t(`cmd.${c.id}`)} value={rawKey(c.id)} onChange={(combo) => set(c.id, combo)} />
        </Row>
      ))}
    </Section>
  );
}

interface Integration {
  context_menu: boolean;
  send_to: boolean;
}

function Windows() {
  const [state, setState] = useState<Integration | null>(null);
  useEffect(() => {
    void call<Integration>("integration.status", {})
      .then(setState)
      .catch(() => {});
  }, []);
  const flip = (part: keyof Integration) => async (on: boolean) => {
    try {
      setState(await call<Integration>("integration.set", { part, on }));
    } catch (e) {
      toastError(e);
    }
  };
  return (
    <Section title="Windows">
      {state && (
        <>
          <Row label={t("ui.context_menu")} hint={t("ui.context_menu_hint")} id="set-menu">
            <Switch checked={state.context_menu} labelledBy="set-menu" onChange={flip("context_menu")} />
          </Row>
          <Row label={t("ui.send_to")} hint={t("ui.send_to_hint")} id="set-sendto">
            <Switch checked={state.send_to} labelledBy="set-sendto" onChange={flip("send_to")} />
          </Row>
        </>
      )}
      <Toggle name="tray" label={t("ui.tray")} hint={t("ui.tray_hint")} />
    </Section>
  );
}

interface ComponentInfo {
  id: string;
  version: string;
  installed: boolean;
  size: number;
}
interface MediaStatus {
  installed: boolean;
  version?: string;
  path?: string;
  bundled?: boolean;
}

function Components() {
  const [media, setMedia] = useState<MediaStatus | null>(null);
  const [own, setOwn] = useState<ComponentInfo | null>(null);
  const look = () => {
    void call<MediaStatus>("media.status", {})
      .then(setMedia)
      .catch(() => {});
    void call<ComponentInfo[]>("components.list", {})
      .then((l) => setOwn(l.find((c) => c.id === "ffmpeg") ?? null))
      .catch(() => {});
  };
  useEffect(look, []);
  if (!media) return null;
  return (
    <Section title={t("ui.components")}>
      {media.installed ? (
        <Row label={`FFmpeg ${media.version ?? ""}`} hint={media.path}>
          {own?.installed && (
            <Button
              small
              icon={<Trash size={14} />}
              onClick={() => call("components.remove", { id: "ffmpeg" }).then(checkFfmpeg).then(look).catch(toastError)}
            >
              {t("ui.remove_size", { size: bytes(own.size) })}
            </Button>
          )}
        </Row>
      ) : (
        <FfmpegPrompt />
      )}
    </Section>
  );
}

export default function Settings() {
  const settings = useApp((s) => s.settings);
  const boot = useApp((s) => s.boot);
  const exportAll = async () => {
    const path = await ipc.pickSave("xnztools-config.json");
    if (path) await ipc.exportSettings(path).then(() => toast(t("ui.saved")), toastError);
  };
  const importAll = async () => {
    const [path] = await ipc.pickFiles(["text"], false);
    if (!path) return;
    try {
      await ipc.importSettings(path);
      await start();
      toast(t("ui.imported"));
    } catch (e) {
      toastError(e);
    }
  };
  return (
    <div className="view">
      <header className="view-head">
        <h1>{t("ui.settings")}</h1>
      </header>
      <div className="view-body scroll settings">
        <Section title={t("ui.appearance")}>
          <Row label={t("ui.theme")}>
            <Segmented
              label={t("ui.theme")}
              value={settings.theme}
              onChange={(theme) => updateSettings({ theme })}
              options={(["auto", "light", "dark"] as const).map((v) => ({ value: v, label: t(`ui.theme_${v}`) }))}
            />
          </Row>
          <Row label={t("ui.language")}>
            <Segmented
              label={t("ui.language")}
              value={settings.lang}
              onChange={(lang) => updateSettings({ lang })}
              options={[
                { value: "auto", label: t("ui.theme_auto") },
                { value: "pt-BR", label: "Português" },
                { value: "en", label: "English" },
              ]}
            />
          </Row>
        </Section>
        <Section title={t("ui.results")}>
          <Row label={t("ui.default_output")} hint={t("ui.default_output_hint")}>
            <OutputPicker value={settings.output} onChange={(output) => updateSettings({ output })} />
          </Row>
        </Section>
        <Windows />
        <Components />
        <Section title={t("ui.privacy")}>
          <Toggle name="read_clipboard" label={t("ui.read_clipboard")} hint={t("ui.read_clipboard_hint")} />
          <Toggle name="history" label={t("ui.keep_history")} hint={t("ui.keep_history_hint")} />
          {settings.history && (
            <Row label={t("ui.history_limit")}>
              <Select
                label={t("ui.history_limit")}
                value={String(settings.history_limit)}
                onChange={(v) => updateSettings({ history_limit: Number(v) })}
                options={["50", "200", "1000"].map((v) => ({ value: v, label: t("ui.n_entries", { n: Number(v) }) }))}
              />
            </Row>
          )}
        </Section>
        <Shortcuts />
        <Section title={t("ui.backup")}>
          <Row label={t("ui.backup_label")} hint={t("ui.backup_hint")}>
            <Button small icon={<UploadSimple size={14} />} onClick={exportAll}>
              {t("ui.export")}
            </Button>
            <Button small icon={<DownloadSimple size={14} />} onClick={importAll}>
              {t("ui.import")}
            </Button>
          </Row>
          <Row label={t("ui.data_folder")} hint={boot.data_dir}>
            <Button small icon={<FolderOpen size={14} />} onClick={() => openPath(boot.data_dir)}>
              {t("ui.open")}
            </Button>
          </Row>
        </Section>
        <Section title={t("ui.about")}>
          <div className="about">
            <img src={mark} alt="" width={40} height={40} />
            <div>
              <strong>xnzTools {boot.version}</strong>{" "}
              {boot.portable && <span className="faint">{t("ui.portable")}</span>}
              <p className="dim">{t("ui.about_line")}</p>
            </div>
          </div>
          <Callout tone="accent">{t("ui.privacy_line")}</Callout>
        </Section>
      </div>
    </div>
  );
}
