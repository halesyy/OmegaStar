import list from "./voices.json" with { type: "json" };

/** A voice an employee can have on a call. */
export type Voice = (typeof list.voices)[number];

export const VOICES: Voice[] = list.voices;

/** The voice of an employee whose `voice` is `id`: the default when they have none, or one this version does not know. */
export const voiceOf = (id: string | null | undefined): Voice =>
  VOICES.find((v) => v.id === id) ?? VOICES.find((v) => v.id === list.default) ?? VOICES[0];

/** The voices as the picker lays them out: women in one column and men in the other, a group for each accent. */
export const VOICE_COLUMNS = [["female", "women"], ["male", "men"]].map(([gender, words]) =>
  [["american", "American"], ["british", "British"]].map(([accent, from]) => ({
    label: `${from} ${words}`,
    voices: VOICES.filter((v) => v.gender === gender && v.accent === accent),
  })));

/** The voice an arrow key, Home or End goes to from the voice `id`. Null for any other key. */
export function voiceBeside(id: string, key: string): string | null {
  const columns = VOICE_COLUMNS.map((groups) => groups.flatMap((g) => g.voices));
  const column = columns.findIndex((voices) => voices.some((v) => v.id === id));
  const row = columns[column].findIndex((v) => v.id === id);
  const last = columns[column].length - 1;
  switch (key) {
    case "ArrowUp": return columns[column][Math.max(0, row - 1)].id;
    case "ArrowDown": return columns[column][Math.min(last, row + 1)].id;
    case "ArrowLeft": return columns[0][Math.min(columns[0].length - 1, row)].id;
    case "ArrowRight": return columns[1][Math.min(columns[1].length - 1, row)].id;
    case "Home": return columns[column][0].id;
    case "End": return columns[column][last].id;
    default: return null;
  }
}
