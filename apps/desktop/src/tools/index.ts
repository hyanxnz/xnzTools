import { type ComponentType, lazy } from "react";
import type { ToolSpec } from "@/lib/types";

/** Dedicated screens. The file name is the tool id: `design.contrast` lives in `design.contrast.tsx`. */
const modules = import.meta.glob<{ default: ComponentType<{ spec: ToolSpec }> }>("./*.tsx");

export const SCREENS: Record<string, ComponentType<{ spec: ToolSpec }>> = Object.fromEntries(
  Object.entries(modules).map(([path, load]) => [path.slice(2, -4), lazy(load)]),
);
