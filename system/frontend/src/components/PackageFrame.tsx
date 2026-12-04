import { createFrameHost, type Grant } from '@brxsys/client'
import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useAuth } from '../auth/AuthContext'
import { useModalFrames } from '../modals/ModalFramesContext'
import { FrameSync } from './frameSync'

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

/** The frame's document once it has its content, from its `DOMContentLoaded` on: its scripts have
 * run by then, which is where a page may put its styles (Vite's dev server does), so it's no longer
 * unstyled and white. `readyState` turns interactive before them. Null until then, for the frame's
 * blank first document, and for a page of another origin. */
function contentOf(frame: HTMLIFrameElement): Document | null {
  try {
    const doc = frame.contentDocument
    const win = frame.contentWindow
    if (!doc || !win || doc.location.protocol === 'about:') return null
    if (doc.readyState === 'complete') return doc
    // The frame's own entry: `instanceof` the shell's PerformanceNavigationTiming would be false.
    const entries = win.performance.getEntriesByType('navigation')
    const [navigation] = entries as PerformanceNavigationTiming[]
    return navigation?.domContentLoadedEventEnd > 0 ? doc : null
  } catch {
    return null
  }
}

/** Calls `onContent` on the first animation frame where the frame has a document other than `gone`
 * with its content. Returns what cancels it. A page of another origin never counts: its `load` does. */
function whenContent(frame: HTMLIFrameElement, gone: Document | null, onContent: () => void) {
  let request = 0
  const check = () => {
    const doc = contentOf(frame)
    if (doc && doc !== gone) onContent()
    else request = requestAnimationFrame(check)
  }
  request = requestAnimationFrame(check)
  return () => cancelAnimationFrame(request)
}

/**
 * A package's page in an iframe, answering its token requests with tokens for the signed-in user
 * in that package.
 *
 * It opens `src`, and goes there again whenever `src` changes to somewhere it isn't: a change of
 * only the fragment (e.g. a notification's deep link into a page that's open already) sets it in
 * place, so the page hears `hashchange` and isn't loaded again. When the page navigates by itself,
 * `onNavigate` gets where it went (path, query and fragment), so the shell's URL can follow, and
 * its `src` changing to that doesn't load it again (see `FrameSync`).
 *
 * It stays hidden until its page has its content: until then the browser paints the frame white,
 * which flashes in the dark theme. The shell's background shows through instead. That goes for its
 * first page, and for every new document after it (when `src` moves it to another page, or the page
 * navigates by itself): it hides again as the old document goes, and shows once the new one has
 * its content, without waiting for its images (its `load`), which a slow one would hold back. A
 * page of another origin can't be looked into, so it shows on `load`. `onLoadedChange` hears when
 * it shows and hides, e.g. for a spinner meanwhile, and `onDocument` gets each new document of the
package's it shows (not those of another origin), once it has its content.
 *
 * Inside the modal host, its page may also open modals (see `ModalHost`).
 */
export function PackageFrame({
  pkg,
  src,
  title,
  className,
  name,
  onNavigate,
  onLoadedChange,
  onDocument,
}: {
  pkg: string
  src: string
  title: string
  className?: string
  /** The frame's name, which its page sees as `window.name`. */
  name?: string
  onNavigate?: (url: string) => void
  onLoadedChange?: (loaded: boolean) => void
  onDocument?: (win: Window) => void
}) {
  const { authFetch } = useAuth()
  const modalFrames = useModalFrames()
  const iframe = useRef<HTMLIFrameElement>(null)
  // The attribute stays as it was: changing it would load the frame again, and add a history entry.
  const [initialSrc] = useState(src)
  // Where the frame is, as far as it's known: where it was sent, or where it said it went.
  const [sync] = useState(() => new FrameSync(src))
  const latestOnNavigate = useRef(onNavigate)
  const [loaded, setLoaded] = useState(false)
  // Cancels waiting for the frame's content; the documents already watched.
  const stopWaiting = useRef<() => void>(() => {})
  const watched = useRef(new WeakSet<Document>())
  const latestShow = useRef(() => {})

  useEffect(() => {
    latestOnNavigate.current = onNavigate
  })

  const latestOnLoadedChange = useRef(onLoadedChange)
  const latestOnDocument = useRef(onDocument)
  useEffect(() => {
    latestOnLoadedChange.current = onLoadedChange
    latestOnDocument.current = onDocument
  })
  useEffect(() => {
    latestOnLoadedChange.current?.(loaded)
  }, [loaded])

  useEffect(() => modalFrames?.register(iframe.current!, pkg), [modalFrames, pkg])

  useEffect(() => {
    const host = createFrameHost({
      mint: (name) =>
        authFetch<Grant>('/api/auth/package-token', { method: 'POST', body: { package: name } }),
    })
    host.register(iframe.current!, pkg)
    return () => host.dispose()
  }, [authFetch, pkg])

  useEffect(() => {
    const win = iframe.current?.contentWindow
    // In place of the frame's current entry: the shell's own navigation already added one.
    const frame = win && {
      current: () => locationOf(win),
      replace: (url: string) => win.location.replace(url),
    }
    sync.go(src, frame ?? null)
  }, [src, sync])

  // Shows the frame, and watches its document if that's new: once it has its content, or on load.
  function show() {
    stopWaiting.current()
    setLoaded(true)
    const win = iframe.current?.contentWindow
    if (!win || locationOf(win) === null || watched.current.has(win.document)) return
    watched.current.add(win.document)
    const report = () => {
      const url = sync.moved(locationOf(win))
      if (url !== null) latestOnNavigate.current?.(url)
    }
    watchHistory(win, report)
    const doc = win.document
    // The old document goes right before the new one is painted, so hide it now, not on React's
    // next render. Not when the frame is being removed (its document goes then too).
    win.addEventListener('pagehide', () => {
      const frame = iframe.current
      if (!frame?.isConnected) return
      flushSync(() => setLoaded(false))
      stopWaiting.current()
      stopWaiting.current = whenContent(frame, doc, show)
    })
    report()
    latestOnDocument.current?.(win)
  }

  useEffect(() => {
    latestShow.current = show
  })

  useEffect(() => {
    // Once, for the first page: later documents start waiting as the one before goes.
    stopWaiting.current = whenContent(iframe.current!, null, () => latestShow.current())
    return () => stopWaiting.current()
  }, [])

  return (
    <iframe
      ref={iframe}
      className={loaded ? className : `${className ?? ''} frame-loading`.trim()}
      src={initialSrc}
      title={title}
      name={name}
      onLoad={show}
    />
  )
}
