import { useEffect, useRef, useState } from "react";
import { samplePlayer } from "../../lib/samplePlayer";
import { toast } from "../../lib/toasts";
import { VOICE_COLUMNS, voiceBeside, voiceOf } from "../../lib/voices";
import { Icon } from "../Icon";
import { Popover } from "../ui";

/** The voice someone has on calls: its name, and a menu of every voice, each with a button to hear it. */
export function VoicePicker({ value, onPick }: {
  /** The id of their voice. Unset: the default. */
  value: string | null | undefined;
  onPick: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const now = voiceOf(value);
  const pick = (id: string) => { setOpen(false); anchor.current?.focus({ preventScroll: true }); if (id !== now.id) onPick(id); };
  return (
    <>
      <button ref={anchor} type="button" className="pick" aria-haspopup="dialog" aria-expanded={open} aria-label={`Voice: ${now.name}`} onClick={() => setOpen((o) => !o)}>
        <span className="pick-text">{now.name}</span><Icon name="chevronDown" size={13} />
      </button>
      <Popover anchor={anchor} open={open} onClose={() => setOpen(false)} width={344} label="Voice">
        <VoiceList value={now.id} onPick={pick} />
      </Popover>
    </>
  );
}

/** Every voice, women beside men. It starts on the one they have, arrow keys move between voices, and closing it stops
 *  the one that is playing. */
function VoiceList({ value, onPick }: { value: string; onPick: (id: string) => void }) {
  const list = useRef<HTMLDivElement>(null);
  const [samples, setSamples] = useState<Record<string, string>>();
  const [playing, setPlaying] = useState<string | null>(null);
  const [player] = useState(() => samplePlayer(setPlaying, () => toast("That voice would not play. Try again.", "err")));
  /** Puts the keyboard on a voice: on its name, or on the button that plays it. */
  const focus = (id: string, part: string) => list.current?.querySelector<HTMLElement>(`[data-voice="${id}"] .${part}`)?.focus();

  useEffect(() => {
    let open = true;
    import("../../lib/voiceSamples").then(
      (m) => { if (open) setSamples(m.VOICE_SAMPLES); },
      () => { if (open) toast("Could not load the voices to hear them. Close this and try again.", "err"); },
    );
    return () => { open = false; player.stop(); };
  }, [player]);
  // Only as it opens: from then on the keyboard is wherever you move it.
  const start = useRef(value);
  useEffect(() => focus(start.current, "voice-name"), []);

  return (
    <div ref={list} className="menu voices" onKeyDown={(ev) => {
      const at = (ev.target as HTMLElement).closest<HTMLElement>("[data-voice]")?.dataset.voice;
      const to = at ? voiceBeside(at, ev.key) : null;
      if (to === null) return;
      ev.preventDefault();
      focus(to, (ev.target as HTMLElement).classList.contains("voice-play") ? "voice-play" : "voice-name");
    }}>
      {VOICE_COLUMNS.map((groups) => (
        <div key={groups[0].label}>
          {groups.map((g) => (
            <div key={g.label} role="group" aria-label={g.label}>
              <div className="pick-group" aria-hidden>{g.label}</div>
              {g.voices.map((v) => {
                const on = playing === v.id;
                return (
                  <div key={v.id} className="voice" data-voice={v.id}>
                    <button
                      type="button" className="menu-item voice-play" data-on={on || undefined} aria-label={on ? `Stop ${v.name}` : `Listen to ${v.name}`} disabled={!samples}
                      onClick={() => { if (on) player.stop(); else if (samples) player.play(v.id, samples[v.id]); }}
                    >
                      <Icon name={on ? "stop" : "play"} size={13} />
                    </button>
                    <button type="button" className="menu-item voice-name" aria-pressed={v.id === value} onClick={() => onPick(v.id)}>
                      <span>{v.name}</span>{v.id === value ? <Icon name="check" size={14} /> : null}
                    </button>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}
