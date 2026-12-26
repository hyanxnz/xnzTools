import { useState } from "react";
import { useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { useCall } from "@/lib/useCall";
import { Button, CopyButton } from "@/ui";
import { Rows } from "@/workbench/Pieces";
import { TextPane } from "@/workbench/TextInput";
import type { TextUnicodeChar, TextUnicodeResult } from "./api/text";

const k = (s: string, a?: Record<string, string | number>) => t(`dev.unicode.s.${s}`, a);
const odd = (c: TextUnicodeChar) => c.invisible || c.bidi || !!c.looks_like;

export default function Unicode() {
  const [{ input }, set] = useToolState("dev.unicode", { input: "" });
  const [only, setOnly] = useState(false);
  const { data } = useCall<TextUnicodeResult>("text.unicode", input ? { text: input } : null, 60);
  const marks = data?.chars.filter(odd).map((c) => ({ from: c.offset, to: c.offset + c.char.length, class: "cm-hit" }));
  const strange = (data?.invisible ?? 0) + (data?.bidi ?? 0) + (data?.confusable ?? 0);
  return (
    <div className="text-bench">
      <div className="panes csv">
        <TextPane title={t("p.text")} value={input} onChange={(v) => set({ input: v })} marks={marks} autoFocus />
        <section className="pane">
          <header className="pane-head">
            <h3>{k("chars")}</h3>
            {data && <span className="dim">{k("counts", { n: data.graphemes, points: data.total })}</span>}
            <span className="grow" />
            {strange > 0 && (
              <Button small aria-pressed={only} onClick={() => setOnly(!only)}>
                {k("odd", { n: strange })}
              </Button>
            )}
          </header>
          <Rows
            label={k("chars")}
            height={44}
            items={(data?.chars ?? []).filter((c) => !only || odd(c))}
            row={(c) => (
              <div className="uni-row" data-odd={odd(c) || undefined}>
                <span className="glyph selectable">{c.invisible ? "·" : c.char}</span>
                <span className="stack grow" style={{ gap: 0 }}>
                  <span className="ellipsis">{c.name.toLowerCase()}</span>
                  <span className="faint ellipsis">
                    {c.invisible || c.bidi || c.looks_like ? (
                      <span className="err-text">
                        {[
                          c.invisible && t("dev.unicode.r.invisible"),
                          c.bidi && t("dev.unicode.r.bidi"),
                          c.looks_like && k("looks_like", { c: c.looks_like }),
                        ]
                          .filter(Boolean)
                          .join(", ")}
                      </span>
                    ) : (
                      `${c.script}, ${c.category}`
                    )}
                  </span>
                </span>
                <span className="mono dim" data-tip="UTF-8">
                  {c.utf8}
                </span>
                <span className="mono">{c.codepoint}</span>
                <CopyButton text={c.codepoint} />
              </div>
            )}
          />
        </section>
      </div>
    </div>
  );
}
