import { ArrowClockwise, ArrowCounterClockwise, Copy, FilePlus, Trash } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { errorText, t } from "@/lib/i18n";
import { call, pageUrl, toError } from "@/lib/ipc";
import { identity, movePages, type PlanItem, parsePlan, writePlan } from "@/lib/pageplan";
import type { AppError, ToolSpec } from "@/lib/types";
import { Button, Callout } from "@/ui";
import { FileBench, type StageProps } from "@/workbench/FileBench";
import type { PdfOpenResult } from "./api/pdf";

const k = (s: string, a?: Record<string, string | number>) => t(`pdf.organize.s.${s}`, a);

/** Pages laid out like prints on a table: pick them up, turn them, put them down elsewhere. */
function Pages({ file, params, onParams }: StageProps) {
  const [doc, setDoc] = useState<PdfOpenResult | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [drop, setDrop] = useState<number | null>(null);
  const anchor = useRef(0);
  const password = String(params.password ?? "");
  useEffect(() => {
    let live = true;
    const timer = setTimeout(() => {
      call<PdfOpenResult>("pdf.open", { path: file.path, password: password || null })
        .then((d) => {
          if (!live) return;
          setDoc(d);
          setError(null);
        })
        .catch((e) => {
          if (!live) return;
          setDoc(null);
          setError(toError(e));
        });
    }, 150);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [file.path, password]);

  if (error)
    return (
      <div className="stage-error">
        <Callout tone="err" title={errorText(error)}>
          {error.detail}
        </Callout>
      </div>
    );
  if (!doc) return <div className="mat" style={{ height: "100%" }} />;
  const text = String(params.plan ?? "");
  const plan: PlanItem[] = (text.trim() && parsePlan(text, doc.pages.length)) || identity(doc.pages.length);
  const save = (items: PlanItem[], pick: Iterable<number> = []) => {
    onParams({ plan: writePlan(items) });
    setPicked(new Set(pick));
  };
  const chosen = picked.size ? picked : null;
  const turn = (by: number) =>
    save(
      plan.map((p, i) => (chosen?.has(i) && p.page !== null ? { ...p, turn: (p.turn + by + 360) % 360 } : p)),
      picked,
    );
  const remove = () => chosen && picked.size < plan.length && save(plan.filter((_, i) => !picked.has(i)));
  const last = Math.max(-1, ...picked);
  const insert = (items: PlanItem[]) =>
    save(
      [...plan.slice(0, last + 1), ...items, ...plan.slice(last + 1)],
      items.map((_, i) => last + 1 + i),
    );
  const click = (i: number, e: React.MouseEvent | React.KeyboardEvent) => {
    if (e.shiftKey) {
      const [a, b] = [Math.min(anchor.current, i), Math.max(anchor.current, i)];
      return setPicked(new Set(Array.from({ length: b - a + 1 }, (_, n) => a + n)));
    }
    anchor.current = i;
    if (e.ctrlKey || e.metaKey) {
      const next = new Set(picked);
      if (!next.delete(i)) next.add(i);
      return setPicked(next);
    }
    setPicked(picked.size === 1 && picked.has(i) ? new Set() : new Set([i]));
  };
  const keys = (e: React.KeyboardEvent) => {
    if (e.key === "Delete") remove();
    else if (e.key.toLowerCase() === "a" && e.ctrlKey) setPicked(new Set(plan.keys()));
    else if (e.key.toLowerCase() === "r" && !e.ctrlKey) turn(e.shiftKey ? -90 : 90);
    else if (e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight") && chosen) {
      const first = Math.min(...picked);
      const to = e.key === "ArrowLeft" ? Math.max(0, first - 1) : Math.min(plan.length, last + 2);
      const next = movePages([...plan.keys()], picked, to);
      save(
        next.map((i) => plan[i]!),
        next.flatMap((i, at) => (picked.has(i) ? [at] : [])),
      );
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const land = () => {
    if (drop !== null && chosen) {
      const order = movePages([...plan.keys()], picked, drop);
      save(
        order.map((i) => plan[i]!),
        order.flatMap((i, at) => (picked.has(i) ? [at] : [])),
      );
    }
    setDrop(null);
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: shortcuts for the page buttons inside
    <div className="pages-view" onKeyDown={keys}>
      <div className="list-head">
        <Button small icon={<ArrowCounterClockwise size={14} />} disabled={!chosen} onClick={() => turn(-90)}>
          {k("turn_left")}
        </Button>
        <Button small icon={<ArrowClockwise size={14} />} disabled={!chosen} onClick={() => turn(90)}>
          {k("turn_right")}
        </Button>
        <Button
          small
          icon={<Copy size={14} />}
          disabled={!chosen}
          onClick={() => insert(plan.filter((_, i) => picked.has(i)))}
        >
          {t("ui.duplicate")}
        </Button>
        <Button small icon={<Trash size={14} />} disabled={!chosen || picked.size >= plan.length} onClick={remove}>
          {k("remove")}
        </Button>
        <Button small icon={<FilePlus size={14} />} onClick={() => insert([{ page: null, turn: 0 }])}>
          {k("blank")}
        </Button>
        <span className="grow" />
        <span className="dim">{chosen ? k("picked", { n: picked.size }) : k("n_pages", { n: plan.length })}</span>
        {text && (
          <Button
            small
            variant="ghost"
            onClick={() => {
              onParams({ plan: "" });
              setPicked(new Set());
            }}
          >
            {t("ui.reset")}
          </Button>
        )}
      </div>
      <div
        className="mat pages scroll"
        role="listbox"
        aria-multiselectable
        aria-label={k("pages")}
        onDragLeave={(e) => e.currentTarget === e.target && setDrop(null)}
      >
        {plan.map((p, i) => {
          const size = p.page === null ? doc.pages[0] : doc.pages[p.page];
          const side = p.turn % 180 !== 0;
          const ratio = size ? size.width / size.height : 0.7;
          return (
            <button
              key={i}
              type="button"
              role="option"
              aria-selected={picked.has(i)}
              aria-label={p.page === null ? k("blank") : k("page_n", { n: p.page + 1 })}
              className="page"
              data-drop={drop === i ? "before" : drop === i + 1 && i === plan.length - 1 ? "after" : undefined}
              draggable
              onClick={(e) => click(i, e)}
              onDragStart={(e) => {
                if (!picked.has(i)) setPicked(new Set([i]));
                e.dataTransfer.effectAllowed = "move";
                e.dataTransfer.setData("text/plain", String(i));
              }}
              onDragOver={(e) => {
                e.preventDefault();
                const r = e.currentTarget.getBoundingClientRect();
                setDrop(e.clientX < r.left + r.width / 2 ? i : i + 1);
              }}
              onDrop={(e) => {
                e.preventDefault();
                land();
              }}
              onDragEnd={() => setDrop(null)}
            >
              <span className="sheet">
                {p.page === null ? (
                  <span className="paper" style={{ width: 130 * Math.min(1, ratio), aspectRatio: ratio }} />
                ) : (
                  <img
                    className="paper"
                    src={pageUrl(file.path, p.page, 280, password)}
                    alt=""
                    loading="lazy"
                    draggable={false}
                    style={{ rotate: `${p.turn}deg`, maxWidth: side ? 130 : 122, maxHeight: side ? 122 : 130 }}
                  />
                )}
              </span>
              <span className="num">{p.page === null ? "–" : p.page + 1}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

export default ({ spec }: { spec: ToolSpec }) => <FileBench spec={spec} Stage={Pages} wide />;
