import { bytes } from "@/lib/format";
import { optionLabel, paramLabel, t, toolName } from "@/lib/i18n";
import type { FileKind, Param, ParamValues, Step, ToolSpec, Workflow } from "@/lib/types";
import { useApp } from "./store";

export const blankFlow = (): Workflow => ({
  id: "",
  name: "",
  steps: [],
  output: { ...useApp.getState().settings.output, replace_original: false },
});

/** What comes out of a step given what goes in. `null` when the step ends the line (a report). */
export function produced(spec: ToolSpec, kinds: FileKind[]): FileKind[] | null {
  if (spec.produces === "report") return null;
  if (spec.produces === "same") {
    const kept = kinds.filter((k) => spec.accepts.includes(k) || spec.accepts.includes("any"));
    return kept.length ? kept : spec.accepts;
  }
  return [spec.produces.kind];
}

export const fits = (spec: ToolSpec, kinds: FileKind[] | null) =>
  kinds !== null &&
  (kinds.includes("any") ||
    kinds.some((k) => spec.accepts.includes(k) || (spec.accepts.includes("any") && k !== "folder")));

/** Kinds arriving at each step, following the enabled ones. The first entry is what the workflow accepts. */
export function kindsAlong(steps: Step[], tools: Map<string, ToolSpec>): (FileKind[] | null)[] {
  const first = tools.get(steps.find((s) => s.enabled)?.tool ?? "");
  let now: FileKind[] | null = first ? first.accepts : ["any"];
  return [...steps, null].map((s) => {
    const here = now;
    const spec = s && tools.get(s.tool);
    if (s?.enabled && spec && now) now = produced(spec, now);
    return here;
  });
}

const show = (tool: string, p: Param, v: unknown) => {
  if (p.type === "size") return bytes(Number(v));
  if (p.type === "bool") return paramLabel(tool, p.key);
  if (p.type === "select") return optionLabel(tool, p.key, String(v));
  return `${String(v)}${p.unit ?? ""}`;
};

/** The two or three choices that tell this step apart, for its card. */
export function summary(spec: ToolSpec, params: ParamValues): string {
  const visible = spec.params.filter((p) =>
    (p.when ?? []).every(([k, any]) => any.includes(params[k] ?? spec.params.find((x) => x.key === k)?.default ?? "")),
  );
  const at = (p: Param) => params[p.key] ?? p.default;
  const says = visible.filter(
    (p) => p.type !== "password" && ![undefined, null, "", false, 0].includes(at(p) as never),
  );
  const changed = says.filter((p) => at(p) !== p.default);
  // Untouched options still say what the step does, so the main ones fill the remaining room.
  const main = says.filter((p) => at(p) === p.default && !p.advanced && p.type !== "bool");
  const pick = [...changed, ...main].slice(0, 3).sort((a, b) => spec.params.indexOf(a) - spec.params.indexOf(b));
  return pick
    .map((p) =>
      p.type === "bool" || p.type === "select" || p.type === "size"
        ? show(spec.id, p, params[p.key] ?? p.default)
        : `${paramLabel(spec.id, p.key)} ${show(spec.id, p, params[p.key] ?? p.default)}`,
    )
    .join(", ");
}

/** Templates carry a translation key as their name. */
export const flowName = (w: Workflow) => (w.name.startsWith("template.") ? t(w.name) : w.name) || t("ui.new_workflow");
export const flowLine = (w: Workflow) =>
  w.steps
    .filter((s) => s.enabled)
    .map((s) => toolName(s.tool))
    .join("  ›  ");
