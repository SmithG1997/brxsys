// Keeping a package's iframe and the shell's URL in step, both ways, without loops: the shell sends
// the frame to a URL (a deep link from a notification, back/forward), and the frame tells the shell
// where it went by itself. Kept apart from PackageFrame so it can be tested without a browser.

/** How the frame gets to a URL. */
export type FrameMove =
  /** It's there already. */
  | { kind: 'none' }
  /** Only the fragment differs: set it in place, so the page's `hashchange` fires and it isn't
   * loaded again. */
  | { kind: 'fragment'; url: string }
  /** Another path or query: load it. */
  | { kind: 'load'; url: string }

function splitHash(url: string): [string, string] {
  const at = url.indexOf('#')
  return at === -1 ? [url, ''] : [url.slice(0, at), url.slice(at)]
}

/**
 * How a frame showing `current` (its path, query and fragment; null when it can't be read, e.g.
 * before its first page) gets to `target`. Leaving the fragment off (`/x#a` to `/x`) is a fragment
 * change too: the page stays and hears `hashchange`, as with any other fragment.
 */
export function frameMove(current: string | null, target: string): FrameMove {
  if (current === target) return { kind: 'none' }
  if (current === null) return { kind: 'load', url: target }
  const [currentRest] = splitHash(current)
  const [targetRest, targetHash] = splitHash(target)
  if (currentRest !== targetRest) return { kind: 'load', url: target }
  // A bare `#` keeps the browser from loading the page again for a URL without a fragment.
  return { kind: 'fragment', url: `${targetRest}${targetHash || '#'}` }
}

/** What `FrameSync` needs of the frame's window. */
export type FrameWindow = {
  /** Where the frame is (as `frameMove`'s `current`). */
  current(): string | null
  /** Goes to `url` in place of the frame's current history entry. */
  replace(url: string): void
}

/**
 * Where the frame is as far as the shell knows: where it was sent, or where it last said it went.
 * The shell's own navigation already added a history entry, so moving the frame replaces its
 * entry rather than adding one. A move the frame reports back that the shell asked for is not
 * handed on (that would loop), nor is the shell's route changing to where the frame said it is.
 */
export class FrameSync {
  private shown: string

  constructor(src: string) {
    this.shown = src
  }

  /** The shell wants the frame at `src`: moves it there, unless it's there already. Returns the
   * move made. */
  go(src: string, frame: FrameWindow | null): FrameMove {
    if (src === this.shown) return { kind: 'none' }
    this.shown = src
    const move = frameMove(frame?.current() ?? null, src)
    if (move.kind !== 'none') frame?.replace(move.url)
    return move
  }

  /** The frame says it's at `url` (null when that can't be read). Returns where the shell should
   * follow, or null when it knows already. */
  moved(url: string | null): string | null {
    if (url === null || url === this.shown) return null
    this.shown = url
    return url
  }
}
