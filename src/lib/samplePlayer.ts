/** Plays the voices' samples, one at a time. */
export type SamplePlayer = {
  /** Plays a voice's sample (a data: URL) from its start, in place of any other. */
  play: (id: string, sample: string) => void;
  stop: () => void;
};

/** `onChange` hears which voice is playing, and null once it stops. `onFail` runs when a sample can't be played. */
export function samplePlayer(onChange: (id: string | null) => void, onFail: () => void): SamplePlayer {
  /** Ends the sample that is playing. */
  let end: (() => void) | null = null;
  const stop = () => end?.();
  const play = (id: string, sample: string) => {
    stop();
    // The page may play what it holds in memory, never a data: URL.
    const bytes = Uint8Array.from(atob(sample.slice(sample.indexOf(",") + 1)), (c) => c.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bytes], { type: "audio/mpeg" }));
    const el = new Audio(url);
    const over = () => {
      if (end !== over) return;
      end = null;
      el.pause();
      // A player that keeps its file keeps a line to the sound system open too (see `holdMedia`).
      el.removeAttribute("src");
      el.load();
      URL.revokeObjectURL(url);
      onChange(null);
    };
    const failed = () => {
      if (end !== over) return;
      over();
      onFail();
    };
    end = over;
    el.addEventListener("ended", over);
    el.addEventListener("error", failed);
    onChange(id);
    el.play().catch(failed);
  };
  return { play, stop };
}
