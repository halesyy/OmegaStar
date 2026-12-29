const files = import.meta.glob<string>("../assets/voices/*.mp3", { query: "?inline", import: "default", eager: true });

/** Each voice saying one short line, as a data: URL, by the voice's id. Loaded only once someone looks at the voices. */
export const VOICE_SAMPLES = Object.fromEntries(Object.entries(files).map(([path, sample]) => [path.replace(/.*\/|\.mp3$/g, ""), sample]));
