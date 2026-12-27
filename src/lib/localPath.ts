import { decoded } from "./format.ts";

/** Where a full local path starts: `/`, `~/` or a drive (`C:\`). Never a second slash after the first: that is another
 *  computer (`//host/share`), and Windows signs in to it as you only to look at a file there. */
export const ROOT = String.raw`(?:~?/(?![\\/])|[A-Za-z]:[\\/])`;
const LOCAL = new RegExp(`^${ROOT}`);

export const isLocal = (path: string) => LOCAL.test(path);

/** The local path a link points at, or null for a web link. A file URL of a drive path (`file:///C:/notes.md`) loses
 *  the slash before its drive, which Windows does not take as part of a path. */
export function linkPath(href: string): string | null {
  const path = href.startsWith("file://") ? decoded(href.slice(7)).replace(/^\/(?=[A-Za-z]:[\\/])/, "") : isLocal(href) ? decoded(href) : "";
  return isLocal(path) ? path : null;
}
