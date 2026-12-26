import type { ToolSpec } from "@/lib/types";
import { FileBench } from "@/workbench/FileBench";
import { TrimStage } from "@/workbench/TrimStage";

export default ({ spec }: { spec: ToolSpec }) => <FileBench spec={spec} Stage={TrimStage} />;
