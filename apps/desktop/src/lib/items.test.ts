import { describe, expect, it } from "vitest";
import type { ItemState } from "@/app/jobs";
import { itemOf } from "./items";

const item = (over: Partial<ItemState>): ItemState => ({
  status: "waiting",
  progress: 0,
  outputs: [],
  bytesIn: 0,
  ms: 0,
  ...over,
});
const job = (...items: ItemState[]) => ({
  index: new Map([
    ["a", 0],
    ["b", 1],
    ["c", 2],
  ]),
  items,
});

describe("which file a result belongs to", () => {
  it("one result per file", () => {
    const items = [item({ status: "done" }), item({ status: "failed" }), item({})];
    expect(["a", "b", "c", "d"].map((p) => itemOf(job(...items), p))).toEqual([...items, undefined]);
  });
  it("joined files: the row of the bad one, not the first", () => {
    const failed = item({ status: "failed", error: { code: "too_large", detail: "b: too large", file: "b" } });
    expect(["a", "b", "c"].map((p) => itemOf(job(failed), p))).toEqual([undefined, failed, undefined]);
  });
  it("joined files: nothing is left waiting", () => {
    const done = item({ status: "done" });
    expect(["a", "b", "c"].map((p) => itemOf(job(done), p))).toEqual([done, undefined, undefined]);
  });
});
