import { createFrameHost, type Grant } from '@brxsys/client'
import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useAuth } from '../auth/AuthContext'

/** The frame's URL: its path, query and fragment. Null while it shows nothing yet, or a page of
 * another origin, which it can't read. */
function locationOf(win: Window): string | null {
  try {
    const { protocol, pathname, search, hash } = win.location
    return protocol === 'about:' ? null : pathname + search + hash
  } catch {
    return null
  }
}

/** Calls `onChange` whenever the frame's document moves to another URL by itself: through its
 * history (as single page apps navigate) or its fragment. A new document is watched again on load. */
function watchHistory(win: Window, onChange: () => void) {
  const { history } = win
  for (const method of ['pushState', 'replaceState'] as const) {
    const original = history[method]
    history[method] = function (this: History, ...args: Parameters<History['pushState']>) {
      original.apply(this, args)
      onChange()
    }
  }
  win.addEventListener('popstate', onChange)
  win.addEventListener('hashchange', onChange)
}

/**
 * A package's page in an iframe, answering its token requests with tokens for the signed-in user
 * in that package.
 *
 * It opens `src`, and goes there again whenever `src` changes to somewhere it isn't. When the page
 * navigates by itself, `onNavigate` gets where it went (path, query and fragment), so the shell's
 * URL can follow, and its `src` changing to that doesn't load it again.
 *
 * It stays hidden until its page has loaded: until then the browser paints the frame white, which
 * flashes in the dark theme. The shell's background shows through instead. That goes for its first
 * page, and for every new document after it (when `src` moves it to another page, or the page
 * navigates by itself): it hides again as the old document goes, and shows on the new one's load.
 */
export function PackageFrame({
  pkg,
  src,
  title,
  className,
  onNavigate,
}: {
  pkg: string
  src: string
  title: string
  className?: string
  onNavigate?: (url: string) => void
}) {
  const { authFetch } = useAuth()
  const iframe = useRef<HTMLIFrameElement>(null)
  // The attribute stays as it was: changing it would load the frame again, and add a history entry.
  const [initialSrc] = useState(src)
  // Where the frame is, as far as it's known: where it was sent, or where it said it went.
  const shown = useRef(src)
  const latestOnNavigate = useRef(onNavigate)
  const [loaded, setLoaded] = useState(false)

  useEffect(() => {
    latestOnNavigate.current = onNavigate
  })

  useEffect(() => {
    const host = createFrameHost({
      mint: (name) =>
        authFetch<Grant>('/api/auth/package-token', { method: 'POST', body: { package: name } }),
    })
    host.register(iframe.current!, pkg)
    return () => host.dispose()
  }, [authFetch, pkg])

  useEffect(() => {
    if (src === shown.current) return
    shown.current = src
    // In place of the frame's current entry: the shell's own navigation already added one.
    iframe.current?.contentWindow?.location.replace(src)
  }, [src])

  const onLoad = () => {
    setLoaded(true)
    const win = iframe.current?.contentWindow
    if (!win) return
    const report = () => {
      const url = locationOf(win)
      if (url === null || url === shown.current) return
      shown.current = url
      latestOnNavigate.current?.(url)
    }
    if (locationOf(win) === null) return
    watchHistory(win, report)
    // The old document goes right before the new one is painted, so hide it now, not on React's
    // next render. Not when the frame is being removed (its document goes then too).
    win.addEventListener('pagehide', () => {
      if (iframe.current?.isConnected) flushSync(() => setLoaded(false))
    })
    report()
  }

  return (
    <iframe
      ref={iframe}
      className={loaded ? className : `${className ?? ''} frame-loading`.trim()}
      src={initialSrc}
      title={title}
      onLoad={onLoad}
    />
  )
}
