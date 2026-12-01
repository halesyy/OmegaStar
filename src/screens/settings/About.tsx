import type { ReactNode } from "react";
import type { BuildChannel, SetupStatus } from "../../api/types";
import { Icon } from "../../components/Icon";
import { openWeb } from "../../components/conversation/CardLink";
import { relTime } from "../../lib/format";
import { checkForUpdate, useUpdateCheck } from "../../lib/update";
import { Row, Swap, dots, sentence } from "./rows";
import supportQr from "./support-qr.svg";

/** What the update check last found, from the update store Settings shares with the sidebar. */
type UpdateCheck = ReturnType<typeof useUpdateCheck>;

const CHANNELS: Record<BuildChannel, string> = { release: "Release", dogfood: "Test build", dev: "Developer build" };

/** What the update check found: the key its line swaps on, then its words. */
function updateLine(channel: BuildChannel, u: UpdateCheck): [string, ReactNode] {
  if (channel === "dev") return ["dev", "Developer builds don't update themselves."];
  if (u.checking) return ["checking", "Checking…"];
  if (u.error) return [`error${u.error}`, <span className="set-err">{sentence(u.error)}</span>];
  if (u.version) return [`v${u.version}`, `OmegaStar ${u.version} is ready. Restart from the sidebar to update.`];
  if (u.at) return [`at${u.at}`, `Up to date. Checked ${relTime(new Date(u.at).toISOString())}.`];
  return ["never", "Checks when OmegaStar opens, then every hour."];
}

/** The About group's line: this version, then what the update check found. */
export function aboutSummary(st: SetupStatus, u: UpdateCheck): string {
  const update = st.build.channel === "dev" ? "developer build"
    : u.checking ? "checking for updates"
    : u.error ? "couldn't check for updates"
    : u.version ? `${u.version} is ready`
    : u.at ? "up to date"
    : null;
  return dots(`OmegaStar ${st.build.version}`, update);
}

/** OmegaStar itself: the commit it was built from, whether a newer version is out (and why not when the check
 *  failed), and Check now. */
export function AboutRow({ st }: { st: SetupStatus }) {
  const u = useUpdateCheck();
  const channel = st.build.channel;
  const [key, line] = updateLine(channel, u);
  return (
    <Row title="OmegaStar" desc={<>Built from {st.build.commit}.<Swap on={key}>{line}</Swap></>}>
      <span className="set-version num">v{st.build.version}</span>
      <span className="tag">{CHANNELS[channel]}</span>
      {st.sandbox && <span className="tag" title="This copy never starts Claude Code, backs up or watches anyone.">Sandbox</span>}
      <button className="btn" disabled={u.checking || channel === "dev"} onClick={checkForUpdate}>Check now</button>
    </Row>
  );
}

/** The page where people who like OmegaStar can buy its maker a coffee. */
const SUPPORT = new URL("https://buymeacoffee.com/futsy");

/** A card under About: a code to scan with your phone, and a button that opens the same page in your browser. */
export function SupportCard() {
  return (
    <div className="set-support">
      <img
        className="set-support-qr" src={supportQr} width={111} height={111}
        alt="QR code for OmegaStar's Buy Me a Coffee page, to donate from your phone. The Buy me a coffee button beside it opens the same page."
      />
      <div>
        <div className="set-title">Support OmegaStar</div>
        <p className="set-support-text">OmegaStar is free and open source. If it saves you time, scan the code with your phone or open the page to buy me a coffee.</p>
        <div className="set-support-act">
          <button type="button" className="btn" onClick={() => openWeb(SUPPORT)}><Icon name="external" size={13} />Buy me a coffee</button>
          <span className="set-support-url">{SUPPORT.host + SUPPORT.pathname}</span>
        </div>
      </div>
    </div>
  );
}
