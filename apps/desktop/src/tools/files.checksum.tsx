import { CheckCircle, FileMagnifyingGlass, Plus, Trash, WarningCircle, XCircle } from "@phosphor-icons/react";
import { useEffect, useMemo } from "react";
import { addFiles, patchBench, toast, useBench, useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { bytes } from "@/lib/format";
import { errorText, t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { Button, CopyButton, Field, IconButton } from "@/ui";
import { EmptyMat } from "@/workbench/FileBench";
import { baseName, Check, Rows, Working } from "@/workbench/Pieces";
import type { HashAlgorithm, HashProgress, HashResult, VerifyResult } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.checksum.s.${s}`, a);
const ALGORITHMS: [HashAlgorithm, string][] = [
  ["sha256", "SHA-256"],
  ["sha1", "SHA-1"],
  ["md5", "MD5"],
  ["sha512", "SHA-512"],
  ["blake3", "BLAKE3"],
  ["crc32", "CRC32"],
];

export default function Checksum({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const [{ algorithms, result, of, expected, verified }, set] = useToolState("files.checksum", {
    algorithms: ["sha256"] as HashAlgorithm[],
    result: null as HashResult | null,
    of: "",
    expected: "",
    verified: null as VerifyResult | null,
  });
  const task = useTask<HashProgress>("files.checksum");
  const key = `${files.map((f) => f.path).join("|")}#${algorithms.join()}`;
  // biome-ignore lint/correctness/useExhaustiveDependencies: calculates whenever the files or the algorithms change
  useEffect(() => {
    if (!files.length || !algorithms.length || of === key) return;
    set({ of: key, result: null, verified: null });
    void task
      .run<HashResult>("files.hash", { paths: files.map((f) => f.path), algorithms })
      .then((r) => r && set({ result: r }));
  }, [key]);

  const verify = async () => {
    const [path] = await ipc.pickFiles([], false);
    if (!path) return;
    const r = await task.run<VerifyResult>("files.verify", { path });
    if (r) set({ verified: r });
  };
  const wanted = expected.trim().toLowerCase().split(/\s+/)[0] ?? "";
  const rows = useMemo(
    () =>
      result?.files.flatMap((f) => [
        { f, a: null as HashAlgorithm | null, name: "" },
        ...ALGORITHMS.filter(([a]) => f.hashes[a]).map(([a, name]) => ({ f, a, name })),
      ]) ?? [],
    [result],
  );
  const match = wanted ? result?.files.find((f) => Object.values(f.hashes).includes(wanted)) : undefined;
  const p = task.progress;
  const working = (
    <Working
      text={p ? `${bytes(p.done)} / ${bytes(p.total)}` : t("ui.working")}
      value={p ? p.done / Math.max(1, p.total) : undefined}
      onCancel={task.cancel}
    />
  );
  const verifyButton = (
    <Button icon={<FileMagnifyingGlass size={15} />} disabled={task.running} onClick={verify}>
      {k("verify")}
    </Button>
  );
  const save = async () => {
    const a = algorithms[0];
    const path = a && (await ipc.pickSave(`checksums.${a}`));
    if (!path || !result) return;
    await ipc.saveText(
      path,
      result.files
        .filter((f) => f.hashes[a])
        .map((f) => `${f.hashes[a]}  ${baseName(f.path)}\n`)
        .join(""),
    );
    toast(t("ui.saved"));
  };
  if (!files.length && !verified)
    return task.running ? (
      working
    ) : (
      <EmptyMat spec={spec} extra={<div style={{ marginTop: 10 }}>{verifyButton}</div>} />
    );
  return (
    <div className="split rev">
      <div className="split-main flush">
        {task.running ? (
          working
        ) : verified ? (
          <Rows
            label={k("verify")}
            items={verified.entries}
            row={(e) => (
              <div className="dup-row">
                {e.status === "ok" ? (
                  <CheckCircle size={15} color="var(--ok)" />
                ) : e.status === "mismatch" ? (
                  <XCircle size={15} color="var(--err)" />
                ) : (
                  <WarningCircle size={15} color="var(--warn)" />
                )}
                <span className="ellipsis grow">{e.name}</span>
                <span className={e.status === "ok" ? "dim" : "err-text"}>{k(`status_${e.status}`)}</span>
              </div>
            )}
          />
        ) : (
          <Rows
            label={k("list")}
            items={rows}
            row={({ f, a, name }) =>
              a ? (
                <div className="hash-row" data-match={(wanted && f.hashes[a] === wanted) || undefined}>
                  <span className="dim">{name}</span>
                  <span className="mono ellipsis selectable grow">{f.hashes[a]}</span>
                  <CopyButton text={f.hashes[a] ?? ""} />
                </div>
              ) : (
                <div className="group-row">
                  <span className="grow ellipsis">{baseName(f.path)}</span>
                  {f.error ? (
                    <span className="err-text">{errorText(f.error)}</span>
                  ) : (
                    <span className="num dim">{bytes(f.size)}</span>
                  )}
                </div>
              )
            }
          />
        )}
        {verified && !task.running && (
          <footer className="bench-foot">
            <strong className="grow">
              {verified.counts.ok === verified.entries.length
                ? k("all_ok", { n: verified.counts.ok })
                : k("some_bad", { n: verified.entries.length - verified.counts.ok, total: verified.entries.length })}
            </strong>
            <Button onClick={() => set({ verified: null })}>{t("ui.close")}</Button>
          </footer>
        )}
      </div>
      <div className="split-controls scroll">
        <Field
          label={k("expected")}
          hint={wanted && match ? undefined : k("expected_hint")}
          error={wanted && result && !match && !task.running ? k("no_match") : undefined}
        >
          {({ id }) => (
            <input
              id={id}
              className="input mono"
              spellCheck={false}
              value={expected}
              aria-invalid={!!wanted && !!result && !match}
              onChange={(e) => set({ expected: e.target.value })}
            />
          )}
        </Field>
        {match && (
          <p className="row" role="status">
            <CheckCircle size={16} color="var(--ok)" /> {k("match", { name: baseName(match.path) })}
          </p>
        )}
        <div className="stack" style={{ gap: 6 }}>
          <span className="field-label">{k("algorithms")}</span>
          {ALGORITHMS.map(([a, name]) => (
            <label key={a} className="row check-line">
              <Check
                checked={algorithms.includes(a)}
                label={name}
                onChange={(v) => set({ algorithms: v ? [...algorithms, a] : algorithms.filter((x) => x !== a) })}
              />
              {name}
            </label>
          ))}
        </div>
        <div className="row">
          <Button small icon={<Plus size={14} />} onClick={async () => addFiles(spec.id, await ipc.pickFiles([]))}>
            {t("ui.choose_files")}
          </Button>
          <IconButton
            small
            label={t("ui.clear_list")}
            icon={<Trash size={14} />}
            onClick={() => {
              patchBench(spec.id, { files: [] });
              set({ result: null, of: "" });
            }}
          />
        </div>
        {verifyButton}
        {result && result.files.length > 0 && <Button onClick={save}>{k("save")}</Button>}
      </div>
    </div>
  );
}
