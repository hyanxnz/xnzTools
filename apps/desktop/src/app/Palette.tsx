import { ClipboardText, Copy, Equals, FlowArrow, type Icon, MagnifyingGlass, Terminal } from "@phosphor-icons/react";
import { useEffect, useMemo, useRef, useState } from "react";
import { bytes } from "@/lib/format";
import { getLang, has, loadLang, optionLabel, paramLabel, t, toolDesc, toolName, useLang } from "@/lib/i18n";
import { ipc, type Target } from "@/lib/ipc";
import { type Entry, type Hit, search, words } from "@/lib/search";
import type { ParamValues } from "@/lib/types";
import { type Answer, answer, generate } from "./answers";
import { openDetected, takeImage, useClipboard } from "./clipboard";
import { COMMANDS, rawKey, showCombo } from "./commands";
import { iconOf } from "./icons";
import { go, openTool, receive, toast, useApp } from "./store";

const LANGS = ["pt-BR", "en"] as const;

/** Tools are findable in both languages whatever the interface speaks. */
function useEntries(): Entry[] {
  const tools = useApp((s) => s.tools);
  const workflows = useApp((s) => s.workflows);
  const lang = useLang();
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    void Promise.all(LANGS.map(loadLang)).then(() => setLoaded(true));
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `loaded` and `lang` change what `t` returns
  return useMemo(() => {
    const all = (key: string) => LANGS.filter((l) => has(key, l)).flatMap((l) => words(t(key, undefined, l)));
    const list: Entry[] = [...tools.values()].map((spec) => ({
      id: spec.id,
      kind: "tool",
      title: toolName(spec.id),
      spec,
      fields: [
        [3, words(toolName(spec.id))],
        [2.4, all(`${spec.id}.name`)],
        [2, all(`${spec.id}.keywords`)],
        [1, words(toolDesc(spec.id))],
      ],
    }));
    for (const c of COMMANDS)
      if (!c.keyOnly)
        list.push({
          id: c.id,
          kind: "command",
          title: t(`cmd.${c.id}`),
          fields: [
            [2.6, all(`cmd.${c.id}`)],
            [1.8, all(`cmd.${c.id}.keywords`)],
          ],
        });
    for (const w of workflows)
      list.push({
        id: w.id,
        kind: "workflow",
        title: w.name,
        fields: [
          [2.8, words(w.name)],
          [1, words(t("ui.workflow"))],
        ],
      });
    return list;
  }, [tools, workflows, lang, loaded]);
}

interface Row {
  key: string;
  group: string;
  icon: Icon;
  title: string;
  detail?: string;
  chips?: string[];
  keys?: string;
  answer?: Answer;
  run: () => void;
}

const chipsOf = (id: string, params: ParamValues) =>
  Object.entries(params)
    .filter(([k]) => k !== "mode")
    .map(
      ([k, v]) =>
        `${paramLabel(id, k)}: ${k.endsWith("size") && typeof v === "number" ? bytes(v) : typeof v === "string" ? optionLabel(id, k, v) : v}`,
    );

/**
 * Search, commands and quick answers. The same component fills the overlay in the main window and the
 * launcher window opened by the global shortcut; `onPick` lets the launcher hand the choice over.
 */
export function Palette({
  onClose,
  onPick,
}: {
  onClose: () => void;
  onPick?: (target: Target & { paths?: string[] }) => void;
}) {
  const entries = useEntries();
  const recents = useApp((s) => s.recents);
  const favorites = useApp((s) => s.favorites);
  const [q, setQ] = useState("");
  const [at, setAt] = useState(0);
  const [made, setMade] = useState<Answer[]>([]);
  const list = useRef<HTMLDivElement>(null);
  const clip = useClipboard();

  useEffect(() => {
    let live = true;
    setMade([]);
    void generate(q)
      .then((a) => live && setMade(a))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [q]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the row builders only close over stable functions
  const rows = useMemo<Row[]>(() => {
    const toolRow = (id: string, group: string, params: ParamValues = {}): Row | null => {
      const spec = useApp.getState().tools.get(id);
      return spec
        ? {
            key: `${group}${id}`,
            group,
            icon: iconOf(id, spec.category),
            title: toolName(id),
            detail: toolDesc(id),
            chips: chipsOf(id, params),
            run: () => (onPick ? onPick({ tool: id, params }) : void openTool(id, { params })),
          }
        : null;
    };
    const entryRow = ({ entry, params }: Hit): Row | null => {
      if (entry.kind === "tool") return toolRow(entry.id, t("ui.tools"), params);
      if (entry.kind === "workflow")
        return {
          key: `w${entry.id}`,
          group: t("ui.workflows"),
          icon: FlowArrow,
          title: entry.title,
          run: () => (onPick ? onPick({ view: `workflow:${entry.id}` }) : go({ view: "workflow", id: entry.id })),
        };
      return {
        key: `c${entry.id}`,
        group: t("ui.commands"),
        icon: Terminal,
        title: entry.title,
        keys: showCombo(rawKey(entry.id)),
        run: () => (onPick ? onPick({ view: `cmd:${entry.id}` }) : COMMANDS.find((c) => c.id === entry.id)?.run()),
      };
    };
    if (!q.trim()) {
      const first: Row[] = clip
        ? clip.paths.length || clip.image
          ? [
              {
                key: "clip",
                group: t("ui.clipboard"),
                icon: ClipboardText,
                title: t("ui.use_clipboard_files"),
                detail: clip.image
                  ? t("ui.an_image")
                  : clip.paths.length === 1
                    ? clip.paths[0]
                    : t("ui.n_files", { n: clip.paths.length }),
                run: () =>
                  clip.image
                    ? onPick
                      ? onPick({ view: "cmd:paste_files" })
                      : void takeImage()
                    : onPick
                      ? onPick({ paths: clip.paths })
                      : void receive(clip.paths),
              },
            ]
          : clip.tools.slice(0, 3).map((d) => ({
              key: `clip${d.tool}`,
              group: t("ui.clipboard"),
              icon: ClipboardText,
              title: toolName(d.tool),
              detail: clip.text.slice(0, 90),
              run: () => (onPick ? onPick({ tool: d.tool, clip: clip.text }) : openDetected(d, clip.text)),
            }))
        : [];
      const seen = new Set<string>();
      for (const id of [...recents.slice(0, 6), ...favorites]) {
        if (seen.has(id) || seen.size >= 9) continue;
        seen.add(id);
        const r = toolRow(id, t("ui.recent"));
        if (r) first.push(r);
      }
      return [
        ...first,
        ...COMMANDS.filter((c) => !c.keyOnly).map((c) =>
          entryRow({ entry: { id: c.id, kind: "command", title: t(`cmd.${c.id}`), fields: [] }, score: 0, params: {} }),
        ),
      ].filter((r): r is Row => !!r);
    }
    const answers = [...answer(q), ...made].map(
      (a, i): Row => ({
        key: `a${i}`,
        group: t("ui.answer"),
        icon: Equals,
        title: a.value,
        detail: a.label,
        answer: a,
        run: () =>
          void ipc.copyText(a.copy ?? a.value).then(() => toast(t("ui.copied_value", { value: a.copy ?? a.value }))),
      }),
    );
    const boost = (id: string) => {
      const r = recents.indexOf(id);
      return (favorites.includes(id) ? 0.25 : 0) + (r >= 0 ? 0.2 / (r + 1) : 0);
    };
    return [
      ...answers,
      ...search(entries, q, boost)
        .map(entryRow)
        .filter((r): r is Row => !!r),
    ];
  }, [q, entries, recents, favorites, clip, made]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new query starts from its best result
  useEffect(() => setAt(0), [q]);
  const active = Math.min(at, rows.length - 1);
  useEffect(() => {
    list.current?.querySelector(`#pal-${active}`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const pick = (r?: Row) => {
    if (!r) return;
    onClose();
    r.run();
  };
  const keys = (e: React.KeyboardEvent) => {
    const jump = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
    if (jump) {
      e.preventDefault();
      setAt(
        Math.abs(jump) === 1
          ? (active + jump + rows.length) % rows.length
          : Math.min(rows.length - 1, Math.max(0, active + jump)),
      );
    } else if (e.key === "Enter" && !e.nativeEvent.isComposing) {
      e.preventDefault();
      e.stopPropagation();
      pick(rows[active]);
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (q) setQ("");
      else onClose();
    }
  };

  return (
    <div className="palette" lang={getLang()}>
      <div className="palette-input">
        <MagnifyingGlass size={17} />
        <input
          autoFocus
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={keys}
          placeholder={t("ui.palette_hint")}
          role="combobox"
          aria-expanded
          aria-controls="palette-list"
          aria-activedescendant={rows.length ? `pal-${active}` : undefined}
          aria-label={t("ui.search_hint")}
          spellCheck={false}
        />
      </div>
      <div ref={list} id="palette-list" role="listbox" aria-label={t("ui.results")} className="palette-list scroll">
        {rows.map((r, i) => (
          <div key={r.key}>
            {r.group !== rows[i - 1]?.group && <div className="palette-group">{r.group}</div>}
            <div
              id={`pal-${i}`}
              role="option"
              tabIndex={-1}
              aria-selected={i === active}
              className={`palette-row ${r.answer ? "answer" : ""}`}
              onPointerMove={() => at !== i && setAt(i)}
              onClick={() => pick(r)}
              onKeyDown={undefined}
            >
              {r.answer?.color ? (
                <span className="answer-color" style={{ background: r.answer.color }} />
              ) : (
                <r.icon size={18} />
              )}
              <span className={r.answer ? "mono answer-value ellipsis" : "palette-title"}>{r.title}</span>
              {r.chips?.map((c) => (
                <span key={c} className="chip">
                  {c}
                </span>
              ))}
              <span className="ellipsis faint grow">{r.detail}</span>
              {r.answer && i === active && (
                <span className="row faint" style={{ gap: 5 }}>
                  <Copy size={13} />
                  {t("ui.enter_copies")}
                </span>
              )}
              {r.keys && <kbd>{r.keys}</kbd>}
            </div>
          </div>
        ))}
        {!rows.length && <p className="palette-none dim">{t("ui.no_results", { q })}</p>}
      </div>
    </div>
  );
}
