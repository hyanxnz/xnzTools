import type { ItemState, Job } from "@/app/jobs";

/** What the job says about one of its files. Joined files share one result, except for an error in one of them. */
export function itemOf(j: Pick<Job, "index" | "items"> | undefined, path: string): ItemState | undefined {
  const at = j?.index.get(path);
  const blamed = j?.items[0]?.error?.file;
  if (blamed !== undefined && j?.index.has(blamed)) return path === blamed ? j.items[0] : undefined;
  return at === undefined ? undefined : j?.items[at];
}
