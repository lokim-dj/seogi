// 시안 결정 (#239): the rows of the minutes' "choices" section, one per area
// where the meeting compared two or more design options. The backend writes
// every row one way, "객실 — 정함: 3번" or "1층 로비 — 미정: 상담 쪽이 예산을
// 보고 고르기로 함"; this reads it back for the report. A row that does not
// read that way (minutes changed by hand) keeps its whole text as the area.

import type { MinutesSection } from "@/bindings";

/** The key of the section in the templates that have it. */
export const CHOICES_KEY = "choices";

export interface Choice {
  area: string;
  /** Settled on an option; false for 미정, and for a row that does not say. */
  decided: boolean;
  /** "정함: 3번", "미정: 정하지 않음"; empty when the row does not say. */
  status: string;
}

export const isChoices = (section: Pick<MinutesSection, "key">) =>
  section.key === CHOICES_KEY;

const ROW = /^(.+?)\s+—\s+((정함|미정)(?::\s*.*)?)$/s;

/** A row read from its text. */
export function choiceOf(text: string): Choice {
  const row = ROW.exec(text.trim());
  if (!row) return { area: text.trim(), decided: false, status: "" };
  return { area: row[1].trim(), decided: row[3] === "정함", status: row[2] };
}
