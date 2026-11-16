import { packageUrl } from '@brxsys/client'
import { Button, EmptyState } from '@brxsys/ui-kit'
import { RefreshCw, TriangleAlert } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { isFrom, parseMessage, type ProviderMessage } from './messages'
import { frameHost } from './session'

/** How often to look whether the iframe's page is there, before its `load` (which waits for every
 * image and script on it). */
const POLL_MS = 100
/** After this long loading, say so, with a retry. */
const SLOW_MS = 20_000
/** How much of a provider's error answer to show. */
const MAX_ERROR_CHARS = 300

type ProviderFrameProps = {
  /** The provider's package. */
  provider: string
  /** The page's path in it, e.g. `/create`. */
  path: string
  title: string
  className?: string
  style?: CSSProperties
  onMessage?: (message: ProviderMessage) => void
  /** Esc pressed in the iframe's page (which takes the keyboard from this page) and not handled there. */
  onEscape?: () => void
}

type FrameState = { state: 'loading'; slow: boolean } | { state: 'shown' } | { state: 'failed'; error: string }

/**
 * A provider's page (its create form, an environment's detail) in an iframe. The page gets the
 * signed-in user's token for its own package from here (the frame host answers it for that
 * package only, see @brxsys/client), and tells this page what happened by `postMessage`.
 *
 * While it loads there's a spinner over it; when it answers an HTTP error or something that isn't
 * a page (both are on the system's origin, so this page can look), the error shows instead, with a
 * retry, rather than the provider's raw answer.
 */
export function ProviderFrame({ provider, path, title, className, style, onMessage, onEscape }: ProviderFrameProps) {
  const frame = useRef<HTMLIFrameElement>(null)
  const handlers = useRef({ onMessage, onEscape })
  const [attempt, setAttempt] = useState(0)
  const [view, setView] = useState<FrameState>({ state: 'loading', slow: false })
  useEffect(() => {
    handlers.current = { onMessage, onEscape }
  })

  useEffect(() => frameHost.register(frame.current!, provider), [provider, attempt])

  useEffect(() => {
    const listen = (event: MessageEvent) => {
      if (!isFrom(event, frame.current)) return
      const message = parseMessage(event.data)
      if (message) handlers.current.onMessage?.(message)
    }
    window.addEventListener('message', listen)
    return () => window.removeEventListener('message', listen)
  }, [])

  // Each attempt: wait for the page to be there, then check what it is.
  useEffect(() => {
    let done = false
    const settle = () => {
      if (done) return
      const page = loadedPage(frame.current)
      if (!page) return
      done = true
      const error = page.document ? pageError(page.document) : null
      setView(error ? { state: 'failed', error } : { state: 'shown' })
      // Esc in the page: the dialog's own Esc doesn't see it.
      page.document?.addEventListener('keydown', (event) => {
        if (event.key === 'Escape' && !event.defaultPrevented) handlers.current.onEscape?.()
      })
    }
    const element = frame.current!
    element.addEventListener('load', settle)
    const poll = window.setInterval(settle, POLL_MS)
    const slow = window.setTimeout(() => {
      if (!done) setView({ state: 'loading', slow: true })
    }, SLOW_MS)
    return () => {
      done = true
      element.removeEventListener('load', settle)
      window.clearInterval(poll)
      window.clearTimeout(slow)
    }
  }, [attempt, provider, path])

  const retry = () => {
    setView({ state: 'loading', slow: false })
    setAttempt((n) => n + 1)
  }

  return (
    <div
      className={['provider-frame', className].filter(Boolean).join(' ')}
      style={view.state === 'failed' ? undefined : style}
      aria-busy={view.state === 'loading'}
    >
      <iframe
        key={attempt}
        ref={frame}
        className="provider-frame-page"
        hidden={view.state === 'failed'}
        title={title}
        src={packageUrl(provider, path)}
      />
      {view.state === 'loading' && (
        <div className="provider-frame-cover">
          <span className="bx-spinner" aria-label="Loading" />
          {view.slow && (
            <>
              <span>The provider's page is taking long to load.</span>
              <Button size="sm" variant="ghost" icon={<RefreshCw />} onClick={retry}>
                Retry
              </Button>
            </>
          )}
        </div>
      )}
      {view.state === 'failed' && (
        <EmptyState
          className="provider-frame-error"
          icon={<TriangleAlert />}
          title="The provider's page didn't load"
          description={view.error}
          action={
            <Button size="sm" icon={<RefreshCw />} onClick={retry}>
              Retry
            </Button>
          }
        />
      )}
    </div>
  )
}

/** The iframe's page, once it's there (parsed, if not all loaded): its document, or none when this
 * page can't see it (another origin). */
function loadedPage(element: HTMLIFrameElement | null): { document: Document | null } | null {
  if (!element) return null
  let document: Document | null
  try {
    document = element.contentDocument
  } catch {
    return { document: null }
  }
  if (!document) return { document: null }
  // Before the navigation starts, it's the iframe's first, empty page.
  if (document.URL === 'about:blank' || document.readyState === 'loading') return null
  return { document }
}

/** Why the page is an error, if it is: an HTTP error status, or an answer that isn't a page. */
function pageError(document: Document): string | null {
  const navigation = document.defaultView?.performance.getEntriesByType('navigation')[0] as
    | (PerformanceNavigationTiming & { responseStatus?: number })
    | undefined
  const status = navigation?.responseStatus ?? 0
  const isPage = document.contentType === 'text/html' || document.contentType === 'application/xhtml+xml'
  if (status < 400 && isPage) return null
  const text = (document.body?.textContent ?? '').trim()
  let said = text
  try {
    const body = JSON.parse(text) as { error?: unknown }
    if (typeof body.error === 'string' && body.error) said = body.error
  } catch {
    // Not JSON: the text as it is.
  }
  if (said.length > MAX_ERROR_CHARS) said = `${said.slice(0, MAX_ERROR_CHARS)}…`
  const what = status >= 400 ? `It answered ${status}` : "It didn't answer a page"
  return said ? `${what}: ${said}` : `${what}.`
}
