import { ArrowCounterClockwise, BookmarkSimple, CaretRight, FloppyDisk, Trash } from "@phosphor-icons/react";
import { useState } from "react";
import { defaults, toast, toastError, useApp } from "@/app/store";
import { errorText, t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { AppError, ParamValues, Preset, ToolSpec } from "@/lib/types";
import { Button, Dialog, Field, IconButton, Menu, type MenuItem } from "@/ui";
import { ParamField, visible } from "./ParamField";
import { PlatformFacts } from "./PlatformFacts";

export const presetName = (p: Preset) => (p.builtin ? t(p.name) : p.name);

export function PresetMenu({
  spec,
  params,
  onApply,
}: {
  spec: ToolSpec;
  params: ParamValues;
  onApply: (p: ParamValues) => void;
}) {
  const all = useApp((s) => s.presets);
  const [naming, setNaming] = useState<string | null>(null);
  const [managing, setManaging] = useState(false);
  const mine = all.filter((p) => p.tool === spec.id);
  const store = async (presets: Preset[]) => {
    useApp.setState({ presets });
    await ipc.savePresets(presets.filter((p) => !p.builtin)).catch(toastError);
  };
  const save = async () => {
    const name = naming?.trim();
    if (!name) return;
    // Secrets never go into presets, which are plain files people share.
    const secret = new Set(spec.params.filter((p) => p.type === "password").map((p) => p.key));
    const safe = Object.fromEntries(Object.entries(params).filter(([k]) => !secret.has(k)));
    await store([
      ...all.filter((p) => p.builtin || p.tool !== spec.id || p.name !== name),
      { id: crypto.randomUUID(), tool: spec.id, name, params: safe },
    ]);
    setNaming(null);
    toast(t("ui.preset_saved", { name }));
  };
  const items: MenuItem[] = [
    ...mine.map((p) => ({ label: presetName(p), onClick: () => onApply({ ...defaults(spec), ...p.params }) })),
    {
      label: t("ui.save_preset"),
      icon: <FloppyDisk size={15} />,
      separator: mine.length > 0,
      onClick: () => setNaming(""),
    },
    { label: t("ui.reset_options"), icon: <ArrowCounterClockwise size={15} />, onClick: () => onApply(defaults(spec)) },
  ];
  if (mine.some((p) => !p.builtin))
    items.push({ label: t("ui.manage_presets"), icon: <Trash size={15} />, onClick: () => setManaging(true) });
  return (
    <>
      <Menu label={t("ui.presets")} icon={<BookmarkSimple size={15} />} items={items}>
        {t("ui.presets")}
      </Menu>
      {naming !== null && (
        <Dialog
          title={t("ui.save_preset")}
          onClose={() => setNaming(null)}
          footer={
            <>
              <Button onClick={() => setNaming(null)}>{t("ui.cancel")}</Button>
              <Button variant="primary" disabled={!naming.trim()} onClick={save}>
                {t("ui.save")}
              </Button>
            </>
          }
        >
          <Field label={t("ui.name")}>
            {({ id }) => (
              <input
                id={id}
                className="input"
                value={naming}
                maxLength={60}
                onChange={(e) => setNaming(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && save()}
              />
            )}
          </Field>
        </Dialog>
      )}
      {managing && (
        <Dialog
          title={t("ui.manage_presets")}
          onClose={() => setManaging(false)}
          footer={<Button onClick={() => setManaging(false)}>{t("ui.close")}</Button>}
        >
          {mine
            .filter((p) => !p.builtin)
            .map((p) => (
              <div key={p.id} className="row">
                <span className="grow ellipsis">{p.name}</span>
                <IconButton
                  label={t("ui.delete_named", { name: p.name })}
                  icon={<Trash size={15} />}
                  onClick={() => store(all.filter((x) => x.id !== p.id))}
                />
              </div>
            ))}
        </Dialog>
      )}
    </>
  );
}

/** Every option of a tool, straight from its declaration. */
export function ParamFields({
  spec,
  values,
  onChange,
  error,
}: {
  spec: ToolSpec;
  values: ParamValues;
  onChange: (patch: ParamValues) => void;
  error?: AppError | null;
}) {
  const [more, setMore] = useState(false);
  const shown = spec.params.filter((p) => visible(p, values));
  const field = (p: (typeof shown)[number]) => (
    <ParamField
      key={p.key}
      tool={spec.id}
      p={p}
      value={values[p.key] ?? p.default}
      onChange={(v) => onChange({ [p.key]: v })}
      error={error?.param === p.key ? (error.detail === "required" ? t("ui.required") : errorText(error)) : undefined}
    />
  );
  const advanced = shown.filter((p) => p.advanced);
  const open = more || advanced.some((p) => p.key === error?.param);
  return (
    <>
      {shown.filter((p) => !p.advanced).map(field)}
      {spec.id.endsWith(".platform") && (
        <PlatformFacts
          tool={spec.id}
          platform={String(values.platform ?? spec.params.find((p) => p.key === "platform")?.default)}
        />
      )}
      {advanced.length > 0 && (
        <>
          <button type="button" className="disclosure" aria-expanded={open} onClick={() => setMore(!more)}>
            <CaretRight size={12} />
            {t("ui.more_options")}
          </button>
          {open && advanced.map(field)}
        </>
      )}
    </>
  );
}
