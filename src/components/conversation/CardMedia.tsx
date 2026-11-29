import { useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { call, errorMessage } from "../../api/client";
import { toast } from "../../lib/toasts";
import { Icon } from "../Icon";
import { Overlay } from "../ui";

/** Whether a path is a video or a recording a card plays, by its extension, as `cards::file_kind` in Rust judges it. */
export const mediaKind = (path: string): "video" | "audio" | null => {
  const ext = /\.([a-z0-9]+)$/i.exec(path)?.[1].toLowerCase() ?? "";
  return ["mp4", "mov", "m4v", "webm"].includes(ext) ? "video" : ["mp3", "m4a", "wav", "ogg"].includes(ext) ? "audio" : null;
};

/**
 * Whether this is the Linux app. Its webview comes with no media parts, and building a player there takes the whole
 * page down, so a card there never builds one: it shows the file with Open.
 */
const NO_PLAYER = "__TAURI_INTERNALS__" in window && /Linux/.test(navigator.platform);

/** Opens a card's file in its own app. */
export const openInApp = (path: string) => call("open_report_path", { path }).catch((err) => toast(errorMessage(err), "err"));

/**
 * A card's video or recording, played in place with the player's own controls, never on its own. It is served a part
 * at a time by the card and its slot (`card_media` in Rust), so only a file the card was allowed to carry plays. A
 * video has Expand, which plays it full-window from where it was. Where it cannot play, it shows a note and Open.
 * Nothing here answers the card.
 */
export function CardMedia({ runId, index, slot, path, label }: {
  /** The run that raised the card. */
  runId: string;
  /** The card's place in the run's cards. */
  index: number;
  /** Which of the card's files: `file`, `files/<n>` or `item/<n>`. */
  slot: string;
  /** Where the file is, for its kind, its name and Open. It plays by its slot, never by this. */
  path: string;
  /** What it is, such as "Before", in place of its name. */
  label?: string;
}) {
  const src = convertFileSrc(`${runId}/${index}/${slot}`, "omega-media");
  // On the card it starts just past the start, so WebKit (the Mac's and Linux's webview) shows the first frame, not black.
  const first = `${src}#t=0.001`;
  const video = mediaKind(path) === "video";
  const name = label ?? path.split(/[\\/]/).pop()!;
  const player = useRef<HTMLVideoElement>(null);
  const sheet = useRef<HTMLVideoElement>(null);
  const [broken, setBroken] = useState(NO_PLAYER);
  // Where the full-window player starts, and whether it carries on playing, taken from the one on the card.
  const [open, setOpen] = useState<{ at: number; playing: boolean } | null>(null);
  const expand = () => {
    const v = player.current;
    setOpen({ at: v?.currentTime ?? 0, playing: !!v && !v.paused && !v.ended });
    v?.pause();
  };
  const close = () => {
    if (player.current && sheet.current) player.current.currentTime = sheet.current.currentTime;
    setOpen(null);
  };
  return (
    <div className="card-file card-media">
      <div className="card-file-head">
        <Icon name="play" size={13} />
        <span className={label ? "card-file-label" : "card-file-name"} title={path}>{name}</span>
        <span className="grow" />
        {video && !broken ? <button className="btn btn-ghost btn-icon btn-sm" aria-label={`Expand ${name}`} data-tip="Expand" onClick={expand}><Icon name="expand" size={14} /></button> : null}
        <button className="btn btn-ghost btn-sm" title="Open in its app" onClick={() => void openInApp(path)}><Icon name="external" size={12} /> Open</button>
      </div>
      {broken ? <p className="card-file-note">It can't play here. Open plays it in its own app.</p>
        : video ? <video ref={player} className="card-media-video" src={first} controls preload="metadata" playsInline aria-label={name} onError={() => setBroken(true)} />
        : <audio className="card-media-audio" src={src} controls preload="metadata" aria-label={name} onError={() => setBroken(true)} />}
      {open ? (
        <Overlay label={name} onClose={close}>
          <div className="lightbox card-media-sheet">
            <video
              ref={sheet} className="lightbox-img card-media-full" src={src} controls playsInline aria-label={name}
              onLoadedMetadata={(e) => { e.currentTarget.currentTime = open.at; if (open.playing) void e.currentTarget.play().catch(() => {}); }}
            />
            <div className="lightbox-bar">
              <span className="lightbox-caption" title={path}>{name}</span>
              <button className="btn btn-sm" onClick={() => void openInApp(path)}><Icon name="external" size={13} /> Open</button>
            </div>
          </div>
        </Overlay>
      ) : null}
    </div>
  );
}
