import { ArrowSquareOut } from "@phosphor-icons/react";
import { patchBench, toastError, useBench } from "@/app/store";
import { errorText, t } from "@/lib/i18n";
import { call, thumbUrl } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { useCall } from "@/lib/useCall";
import { Button, Callout, CopyButton } from "@/ui";
import { EmptyMat } from "@/workbench/FileBench";
import { entryOf, PathField } from "@/workbench/Pieces";
import { Split, Values } from "@/workbench/Screen";
import type { TextScanCode, TextScanResult } from "./api/text";

const ORDER = ["ssid", "password", "security", "hidden", "name", "city", "amount", "description", "key", "url"];
const inOrder = (d: Record<string, string>) =>
  Object.entries(d).sort(([a], [b]) => ORDER.indexOf(a) - ORDER.indexOf(b));

/** Readers give the centers of the three big squares of a QR code: its outline is a bit further out. */
export function outline(c: TextScanCode): [number, number][] {
  if (c.format !== "qr_code") return c.points;
  const n = c.points.length;
  const [cx, cy] = [c.points.reduce((s, p) => s + p[0], 0) / n, c.points.reduce((s, p) => s + p[1], 0) / n];
  return c.points.map(([x, y]) => [cx + (x - cx) * 1.4, cy + (y - cy) * 1.4]);
}

const k = (s: string, a?: Record<string, string | number>) => t(`general.scan.s.${s}`, a);

export default function Scan({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const path = files[0]?.path;
  const { data, error } = useCall<TextScanResult>("text.scan", path ? { path } : null, 0);
  if (!path)
    return (
      <EmptyMat
        spec={spec}
        extra={
          <p className="faint" style={{ marginTop: 12 }}>
            {k("hint")}
          </p>
        }
      />
    );
  return (
    <Split
      mat
      controls={
        <>
          <PathField
            label={t("ui.picture")}
            kinds={["image"]}
            value={path}
            onChange={(p) => patchBench(spec.id, { files: [entryOf(p, "image")] })}
          />
          {error && <Callout tone="err" title={errorText(error)} />}
          {data && !data.codes.length && (
            <Callout tone="warn" title={k("none")}>
              {k("none_hint")}
            </Callout>
          )}
          {data?.codes.map((c, i) => (
            <section key={i} className="rule">
              <div className="row">
                <span className="num code-no">{i + 1}</span>
                <h3 className="grow">{t(`general.scan.r.${c.content}`)}</h3>
                <span className="faint">{c.format.replaceAll("_", " ").toUpperCase()}</span>
              </div>
              {Object.keys(c.details).length > 0 ? (
                <Values
                  rows={inOrder(c.details).map(([key, v]) => ({
                    label: t(`general.scan.r.${key}`),
                    value: v === "true" ? t("ui.yes") : v === "false" ? t("ui.no") : v,
                    copy: v,
                  }))}
                />
              ) : (
                <p className="mono selectable" style={{ overflowWrap: "anywhere" }}>
                  {c.text}
                </p>
              )}
              <div className="row">
                <CopyButton text={c.text}>{t("ui.copy")}</CopyButton>
                {/* The address is written out above: nothing opens without the user reading it. */}
                {c.content === "url" && /^https?:/i.test(c.text) && (
                  <Button
                    small
                    icon={<ArrowSquareOut size={14} />}
                    onClick={() => call("shell.open_url", { url: c.text }).catch(toastError)}
                  >
                    {k("open")}
                  </Button>
                )}
              </div>
            </section>
          ))}
        </>
      }
    >
      <div className="code-stage">
        {data && (
          <div className="scan-image" style={{ aspectRatio: `${data.width} / ${data.height}` }}>
            <img src={thumbUrl(path, 1600)} alt="" draggable={false} />
            <svg viewBox={`0 0 ${data.width} ${data.height}`} aria-hidden>
              {data.codes.map((c, i) => (
                <polygon
                  key={i}
                  points={outline(c)
                    .map((p) => p.join(","))
                    .join(" ")}
                />
              ))}
            </svg>
            {data.codes.map((c, i) => (
              <span
                key={i}
                className="num code-no"
                style={{
                  position: "absolute",
                  left: `${(Math.min(...outline(c).map((p) => p[0])) / data.width) * 100}%`,
                  top: `${(Math.min(...outline(c).map((p) => p[1])) / data.height) * 100}%`,
                }}
              >
                {i + 1}
              </span>
            ))}
          </div>
        )}
      </div>
    </Split>
  );
}
