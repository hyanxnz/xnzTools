import { CaretRight, DownloadSimple, Plus } from "@phosphor-icons/react";
import { ipc } from "@/lib/ipc";
import { t } from "@/lib/i18n";
import type { Workflow } from "@/lib/types";
import { Button } from "@/ui";
import { blankFlow, flowLine, flowName } from "./flow";
import { iconOf } from "./icons";
import { go, toastError, useApp } from "./store";

function FlowRow({ flow, onOpen }: { flow: Workflow; onOpen: () => void }) {
  const tools = useApp((s) => s.tools);
  return (
    <li>
      <button type="button" className="tool-open flow-row" onClick={onOpen}>
        <span className="flow-icons" aria-hidden>
          {flow.steps.slice(0, 5).map((s, i) => {
            const Glyph = iconOf(s.tool, tools.get(s.tool)?.category ?? "general");
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: a tool can appear twice in a workflow
              <span key={i} className="row" style={{ gap: 3 }}>
                {i > 0 && <CaretRight size={9} className="faint" />}
                <Glyph size={17} />
              </span>
            );
          })}
        </span>
        <span className="tool-text">
          <span className="tool-name">{flowName(flow)}</span>
          <span className="dim tool-desc">{flowLine(flow)}</span>
        </span>
      </button>
    </li>
  );
}

/** `new` and `template:<id>` are drafts: nothing is stored until the user saves. */
export default function Workflows() {
  const mine = useApp((s) => s.workflows);
  const templates = useApp((s) => s.boot.templates);
  const open = (id: string) => go({ view: "workflow", id });
  const create = () => {
    useApp.setState((s) => ({ tool: { ...s.tool, "flow:new": blankFlow() } }));
    open("new");
  };
  const load = async () => {
    const [path] = await ipc.pickFiles(["text"], false);
    if (!path) return;
    try {
      const wf = await ipc.importWorkflow(path);
      useApp.setState((s) => ({ workflows: [...s.workflows.filter((w) => w.id !== wf.id), wf] }));
      open(wf.id);
    } catch (e) {
      toastError(e);
    }
  };
  return (
    <div className="view">
      <header className="view-head">
        <h1>{t("ui.workflows")}</h1>
        <p className="dim ellipsis grow">{t("ui.workflows_sub")}</p>
        <Button icon={<DownloadSimple size={15} />} onClick={load}>
          {t("ui.import")}
        </Button>
        <Button variant="primary" icon={<Plus size={15} />} onClick={create}>
          {t("ui.new_workflow")}
        </Button>
      </header>
      <div className="view-body scroll category-body">
        {mine.length > 0 && (
          <ul className="flow-list" aria-label={t("ui.my_workflows")}>
            {mine.map((w) => (
              <FlowRow key={w.id} flow={w} onOpen={() => open(w.id)} />
            ))}
          </ul>
        )}
        <h2 className="list-title">{t("ui.start_from")}</h2>
        <ul className="flow-list">
          {templates.map((w) => (
            <FlowRow key={w.id} flow={w} onOpen={() => open(`template:${w.id}`)} />
          ))}
        </ul>
      </div>
    </div>
  );
}
