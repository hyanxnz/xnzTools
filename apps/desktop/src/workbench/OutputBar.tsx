import { CaretDown, FolderOpen, SlidersHorizontal } from "@phosphor-icons/react";
import { useApp } from "@/app/store";
import { t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { OutputOptions } from "@/lib/types";
import { Button, Field, IconButton, Popover, Select, Switch } from "@/ui";

const tail = (p: string) => p.split(/[\\/]/).filter(Boolean).slice(-2).join("\\");

/** Where results go and what they are called. */
export function OutputPicker({
  value,
  onChange,
  single,
}: {
  value: OutputOptions;
  onChange: (o: OutputOptions) => void;
  single?: boolean;
}) {
  const set = (patch: Partial<OutputOptions>) => onChange({ ...value, ...patch });
  const fallback = useApp((s) => s.settings.output.dir);
  const pick = async () => {
    const dir = await ipc.pickFolder();
    if (dir) set({ dir, replace_original: false });
  };
  const where = value.replace_original ? t("ui.replace_original") : value.dir ? tail(value.dir) : t("ui.same_folder");
  return (
    <div className="row output" style={{ gap: 4 }}>
      <Popover
        trigger={(p) => (
          <Button {...p} icon={<FolderOpen size={15} />} data-tip={value.dir ?? undefined}>
            <span className="faint">{t("ui.save_to")}</span>
            <span className="ellipsis" style={{ maxWidth: 220 }}>
              {where}
            </span>
            <CaretDown size={12} />
          </Button>
        )}
      >
        {(close) => (
          <div role="menu">
            {[
              {
                on: !value.dir && !value.replace_original,
                label: t("ui.same_folder"),
                run: () => set({ dir: null, replace_original: false }),
              },
              ...(fallback && fallback !== value.dir
                ? [{ on: false, label: tail(fallback), run: () => set({ dir: fallback, replace_original: false }) }]
                : []),
              { on: !!value.dir && !value.replace_original, label: t("ui.choose_folder"), run: pick },
              ...(single
                ? []
                : [
                    {
                      on: value.replace_original,
                      label: t("ui.replace_original"),
                      run: () => set({ dir: null, replace_original: true }),
                    },
                  ]),
            ].map((o) => (
              <button
                key={o.label}
                type="button"
                role="menuitemradio"
                aria-checked={o.on}
                className="menu-item check"
                onClick={() => {
                  close();
                  void o.run();
                }}
              >
                {o.label}
              </button>
            ))}
            {value.replace_original && <p className="field-hint menu-note">{t("ui.replace_hint")}</p>}
          </div>
        )}
      </Popover>
      <Popover trigger={(p) => <IconButton {...p} label={t("ui.naming")} icon={<SlidersHorizontal size={15} />} />}>
        {() => (
          <div className="stack" style={{ padding: 8, width: 280, gap: 12 }}>
            <Field label={t("ui.pattern")} hint={t("ui.pattern_hint")}>
              {({ id }) => (
                <input
                  id={id}
                  className="input mono"
                  placeholder="{name}"
                  value={value.pattern}
                  onChange={(e) => set({ pattern: e.target.value })}
                />
              )}
            </Field>
            <Field label={t("ui.subfolder")}>
              {({ id }) => (
                <input
                  id={id}
                  className="input"
                  value={value.subfolder ?? ""}
                  onChange={(e) => set({ subfolder: e.target.value || null })}
                />
              )}
            </Field>
            <Field label={t("ui.conflict")}>
              {({ id }) => (
                <Select
                  id={id}
                  value={value.conflict}
                  onChange={(conflict) => set({ conflict })}
                  options={(["rename", "overwrite", "skip"] as const).map((v) => ({
                    value: v,
                    label: t(`ui.conflict_${v}`),
                  }))}
                />
              )}
            </Field>
            {!single && (
              <Field label={t("ui.replace_original")} hint={t("ui.replace_hint")} inline>
                {({ id }) => (
                  <Switch
                    checked={value.replace_original}
                    labelledBy={`${id}-l`}
                    onChange={(v) => set({ replace_original: v })}
                  />
                )}
              </Field>
            )}
          </div>
        )}
      </Popover>
    </div>
  );
}
