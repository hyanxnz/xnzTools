import { ArrowCounterClockwise, ArrowDown, ArrowUp, FolderPlus, Plus, Trash, X } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { addFiles, patchBench, toast, toastError, useBench, useToolState } from "@/app/store";
import { errorText, t } from "@/lib/i18n";
import { call, ipc, toError } from "@/lib/ipc";
import type { AppError, ToolSpec } from "@/lib/types";
import { Button, Field, IconButton, Menu, Select, Switch } from "@/ui";
import { EmptyMat, verb } from "@/workbench/FileBench";
import { baseName, Rows } from "@/workbench/Pieces";
import { Num } from "@/workbench/Screen";
import type { RenameApplyResult, RenamePlanResult, RenameRule, UndoMovesResult } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.rename.s.${s}`, a);
type Kind = RenameRule["type"];
const FRESH: { [K in Kind]: Extract<RenameRule, { type: K }> } = {
  replace: { type: "replace", find: "", with: "", regex: false, case_sensitive: false, all: true },
  insert: { type: "insert", text: "", place: "start", at: 0 },
  number: { type: "number", start: 1, step: 1, padding: 2, place: "end", separator: "-" },
  template: { type: "template", pattern: "{name}" },
  date: { type: "date", of: "modified", format: "YYYY-MM-DD", place: "start", separator: "-" },
  case: { type: "case", mode: "lower" },
  cleanup: { type: "cleanup", trim: true, spaces: "keep", remove_accents: false },
  remove: { type: "remove", from: 0, count: 1, from_end: false },
  extension: { type: "extension", mode: "lower", to: "" },
};

/** A rule that is still empty changes nothing, and the planner would refuse it. */
const active = (r: RenameRule) =>
  !(
    (r.type === "replace" && !r.find) ||
    (r.type === "insert" && !r.text) ||
    (r.type === "template" && !r.pattern) ||
    (r.type === "extension" && r.mode === "replace" && !r.to) ||
    (r.type === "remove" && !r.count)
  );

function RuleFields({ rule, set }: { rule: RenameRule; set: (patch: Record<string, unknown>) => void }) {
  const text = (label: string, key: string, value: string, placeholder?: string) => (
    <Field label={label}>
      {({ id }) => (
        <input
          id={id}
          className="input"
          spellCheck={false}
          value={value}
          placeholder={placeholder}
          onChange={(e) => set({ [key]: e.target.value })}
        />
      )}
    </Field>
  );
  const flag = (label: string, key: string, value: boolean) => (
    <Field label={label} inline>
      {({ id }) => <Switch checked={value} labelledBy={`${id}-l`} onChange={(v) => set({ [key]: v })} />}
    </Field>
  );
  const pick = (label: string, key: string, value: string, options: string[]) => (
    <Field label={label}>
      {({ id }) => (
        <Select
          id={id}
          value={value}
          options={options.map((o) => ({ value: o, label: k(`o.${o}`) }))}
          onChange={(v) => set({ [key]: v })}
        />
      )}
    </Field>
  );
  const num = (label: string, key: string, value: number, min = 0) => (
    <Field label={label}>
      {({ id }) => (
        <Num id={id} width="100%" value={value} min={min} max={1e6} onChange={(v) => set({ [key]: Math.trunc(v) })} />
      )}
    </Field>
  );
  const place = (r: { place?: string; at?: number }) => (
    <div className="pair">
      {pick(k("place"), "place", r.place ?? "end", ["start", "end", "position"])}
      {r.place === "position" && num(k("at"), "at", r.at ?? 0)}
    </div>
  );
  switch (rule.type) {
    case "replace":
      return (
        <>
          {text(k("find"), "find", rule.find)}
          {text(k("with"), "with", rule.with ?? "")}
          {flag(k("regex"), "regex", !!rule.regex)}
          {flag(k("case_sensitive"), "case_sensitive", !!rule.case_sensitive)}
        </>
      );
    case "insert":
      return (
        <>
          {text(k("text"), "text", rule.text)}
          {place(rule)}
        </>
      );
    case "number":
      return (
        <>
          <div className="pair">
            {num(k("start"), "start", rule.start ?? 1)}
            {num(k("step"), "step", rule.step ?? 1, 1)}
            {num(k("padding"), "padding", rule.padding ?? 0)}
          </div>
          {place(rule)}
          {text(k("separator"), "separator", rule.separator ?? "-")}
        </>
      );
    case "date":
      return (
        <>
          {pick(k("of"), "of", rule.of ?? "modified", ["modified", "created"])}
          {text(k("format"), "format", rule.format ?? "YYYY-MM-DD")}
          {place(rule)}
        </>
      );
    case "template":
      return (
        <Field label={k("pattern")} hint={k("tokens")}>
          {({ id }) => (
            <input
              id={id}
              className="input mono"
              spellCheck={false}
              value={rule.pattern}
              onChange={(e) => set({ pattern: e.target.value })}
            />
          )}
        </Field>
      );
    case "case":
      return pick(k("mode"), "mode", rule.mode, ["lower", "upper", "title", "sentence"]);
    case "extension":
      return (
        <div className="pair">
          {pick(k("mode"), "mode", rule.mode, ["lower", "upper", "replace"])}
          {rule.mode === "replace" && text(k("to"), "to", rule.to ?? "", "jpg")}
        </div>
      );
    case "cleanup":
      return (
        <>
          {pick(k("spaces"), "spaces", rule.spaces ?? "keep", ["keep", "underscore", "dash", "remove"])}
          {flag(k("remove_accents"), "remove_accents", !!rule.remove_accents)}
        </>
      );
    case "remove":
      return (
        <>
          <div className="pair">
            {num(k("count"), "count", rule.count)}
            {num(k("from"), "from", rule.from ?? 0)}
          </div>
          {flag(k("from_end"), "from_end", !!rule.from_end)}
        </>
      );
  }
}

export default function Rename({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const [{ rules }, set] = useToolState("files.rename", { rules: [{ ...FRESH.replace }] as RenameRule[] });
  const [plan, setPlan] = useState<RenamePlanResult | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [busy, setBusy] = useState(false);
  const live = rules.filter(active);

  useEffect(() => {
    if (!files.length) return setPlan(null);
    const abort = new AbortController();
    const timer = setTimeout(() => {
      call<RenamePlanResult>(
        "files.rename_plan",
        { paths: files.map((f) => f.path), rules: rules.filter(active) },
        { signal: abort.signal },
      )
        .then((p) => {
          if (abort.signal.aborted) return;
          setPlan(p);
          setError(null);
        })
        .catch((e) => !abort.signal.aborted && setError(toError(e)));
    }, 120);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [files, rules]);

  const can = !!plan && !error && plan.ok > 0 && plan.problems === 0 && !busy;
  const undo = async (journal_id: string, before: typeof files) => {
    try {
      const r = await call<UndoMovesResult>("files.undo_moves", { journal_id });
      toast(t("ui.undone", { n: r.restored }), r.skipped.length ? { tone: "err" } : {});
      if (!r.skipped.length) patchBench(spec.id, { files: before });
    } catch (e) {
      toastError(e);
    }
  };
  const apply = async () => {
    if (!can || !plan) return;
    setBusy(true);
    try {
      const r = await call<RenameApplyResult>("files.rename_apply", { paths: files.map((f) => f.path), rules: live });
      const before = files;
      const names = new Map(plan.items.map((i) => [i.path, i.new_name]));
      const after = files.map((f) => {
        const name = names.get(f.path) ?? f.name;
        return { ...f, name, path: f.path.slice(0, f.path.length - baseName(f.path).length) + name };
      });
      // Applying the same rules twice is rarely wanted, so they start over.
      set({ rules: [{ ...FRESH.replace }] });
      patchBench(spec.id, { files: after });
      toast(k("done", { n: r.renamed }), {
        action: { label: t("ui.undo"), run: () => void undo(r.journal_id, before) },
      });
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  };
  const latest = useRef(apply);
  latest.current = apply;
  useEffect(() => {
    const go = () => void latest.current();
    addEventListener("xnz:run", go);
    return () => removeEventListener("xnz:run", go);
  }, []);

  if (!files.length) return <EmptyMat spec={spec} />;
  const patchRule = (i: number, patch: Record<string, unknown>) =>
    set({ rules: rules.map((r, j) => (j === i ? ({ ...r, ...patch } as RenameRule) : r)) });
  const swap = (i: number, j: number) => {
    const next = [...rules];
    [next[i], next[j]] = [next[j]!, next[i]!];
    set({ rules: next });
  };
  const items =
    plan?.items ??
    files.map((f) => ({ path: f.path, new_name: f.name, status: "unchanged" as const, reason: undefined }));
  return (
    <div className="split rev">
      <div className="split-main flush">
        <div className="list-head">
          <span className="dim">{t("ui.n_files", { n: files.length })}</span>
          <span className="grow" />
          <Button
            small
            variant="ghost"
            icon={<Plus size={14} />}
            onClick={async () => addFiles(spec.id, await ipc.pickFiles([]))}
          >
            {t("ui.choose_files")}
          </Button>
          <Button
            small
            variant="ghost"
            icon={<FolderPlus size={14} />}
            onClick={async () => {
              const d = await ipc.pickFolder();
              if (d) await addFiles(spec.id, [d]);
            }}
          >
            {t("ui.choose_folder")}
          </Button>
          <IconButton
            small
            label={t("ui.clear_list")}
            icon={<Trash size={14} />}
            onClick={() => patchBench(spec.id, { files: [] })}
          />
        </div>
        <Rows
          label={k("preview")}
          items={items}
          row={(i, n) => (
            <div className="rename-row" data-status={i.status}>
              <span className="ellipsis dim">{baseName(i.path)}</span>
              <span className="faint" aria-hidden>
                →
              </span>
              <span className="ellipsis name">{i.new_name}</span>
              {i.reason && <span className="err-text ellipsis">{t(`files.reason.${i.reason}`)}</span>}
              <IconButton
                small
                label={t("ui.remove_from_list")}
                icon={<X size={12} />}
                onClick={() => patchBench(spec.id, { files: files.filter((_, j) => j !== n) })}
              />
            </div>
          )}
        />
        <footer className="bench-foot">
          <span className={`grow ellipsis ${error || plan?.problems ? "err-text" : "dim"}`} role="status">
            {error
              ? `${errorText(error)} ${error.detail}`
              : plan?.problems
                ? k("problems", { n: plan.problems })
                : plan
                  ? k(plan.ok ? "will" : "will_none", { n: plan.ok })
                  : ""}
          </span>
          <Button
            variant="primary"
            className="run"
            disabled={!can}
            onClick={apply}
            icon={busy ? <ArrowCounterClockwise size={14} /> : undefined}
          >
            {verb(spec)}
          </Button>
        </footer>
      </div>
      <div className="split-controls scroll">
        {rules.map((r, i) => (
          <section key={i} className="rule">
            <header className="row" style={{ gap: 2 }}>
              <h3 className="grow">{k(`rule.${r.type}`)}</h3>
              <IconButton
                small
                label={t("ui.move_up")}
                icon={<ArrowUp size={13} />}
                disabled={i === 0}
                onClick={() => swap(i, i - 1)}
              />
              <IconButton
                small
                label={t("ui.move_down")}
                icon={<ArrowDown size={13} />}
                disabled={i === rules.length - 1}
                onClick={() => swap(i, i + 1)}
              />
              <IconButton
                small
                label={k("remove_rule")}
                icon={<X size={13} />}
                onClick={() => set({ rules: rules.filter((_, j) => j !== i) })}
              />
            </header>
            <RuleFields rule={r} set={(p) => patchRule(i, p)} />
          </section>
        ))}
        <Menu
          label={k("add_rule")}
          align="start"
          items={(Object.keys(FRESH) as Kind[]).map((type) => ({
            label: k(`rule.${type}`),
            onClick: () => set({ rules: [...rules, { ...FRESH[type] }] }),
          }))}
        >
          {k("add_rule")}
        </Menu>
      </div>
    </div>
  );
}
