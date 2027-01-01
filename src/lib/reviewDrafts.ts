import type { Run } from "../api/types";
import { storageGet, storageSet } from "./storage.ts";

// Private drafts belong to this device and this revision. A newer run never inherits ticks.
type ReviewDraft = { ticks?: Record<string, boolean>; notes?: Record<string, string | undefined> };
const key = (id: string, index: number) => `omega.review.${id}.${index}`;
export function reviewDraft(id: string, index: number): ReviewDraft {
  const raw = storageGet(key(id, index));
  if (!raw) return {};
  try {
    const { ticks, notes } = JSON.parse(raw);
    const valid = (values: unknown, type: "boolean" | "string") =>
      values && typeof values === "object" && !Array.isArray(values) && Object.values(values).every((value) => typeof value === type);
    return { ticks: valid(ticks, "boolean") ? ticks : undefined, notes: valid(notes, "string") ? notes : undefined };
  } catch {
    return {};
  }
}

export function saveReview(id: string, index: number, draft: ReviewDraft | null) {
  storageSet(key(id, index), draft ? JSON.stringify(draft) : "");
}

/** Your comments on the lists still open in `runs`, to talk over in a message. Ticks never go in one. */
export function reviewNotes(runs: Run[]): string {
  return runs.flatMap((run) => run.cards.flatMap((c, index) => {
    if (c.answer || c.ask.type !== "items") return [];
    const { notes } = reviewDraft(run.id, index);
    return c.ask.items.flatMap((item) => {
      const note = notes?.[item.id]?.trim();
      return note ? [`${item.id} · ${note}`] : [];
    });
  })).join("\n");
}
