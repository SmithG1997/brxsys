import { createFrameHost, type FrameHost } from './host'
import { TOKEN_REQUEST, isTokenResponse, type Grant, type TokenRequest } from './protocol'

export type SessionState =
  | { status: 'loading' }
  /** Not inside a frame that can give tokens, e.g. the page was opened on its own. */
  | { status: 'anonymous' }
  | { status: 'ready'; grant: Grant; expiresAt: number }
  /** Asking failed; it's retried. A previous grant is kept while it's still valid. */
  | { status: 'error'; error: string }

export type Session = {
  getState: () => SessionState
  /** Calls `listener` on every change; returns an unsubscribe function. Fits `useSyncExternalStore`. */
  subscribe: (listener: () => void) => () => void
  /** The current token, after the first answer (or none) has arrived. */
  token: () => Promise<string | null>
  /** `fetch` with the token in `Authorization`, when there is one. */
  fetch: (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>
  /**
   * A frame host that mints tokens with this session's token, for embedding other packages'
   * pages in this one.
   */
  frameHost: () => FrameHost
  /** Stops refreshing. */
  close: () => void
}

export type SessionOptions = {
  /** How long to wait for the parent's answer, in ms. */
  timeout?: number
}

const REFRESH_BEFORE_MS = 60_000
const RETRY_MIN_MS = 1_000
const RETRY_MAX_MS = 30_000

/**
 * The page side of the token handshake: asks the embedding frame for a token for this user and
 * this package, and asks again before it expires. The page itself loads anonymously; calls made
 * with `session.fetch` carry the user.
 */
export function createSession({ timeout = 10_000 }: SessionOptions = {}): Session {
  const listeners = new Set<() => void>()
  let state: SessionState = { status: 'loading' }
  let lastGrant: { grant: Grant; expiresAt: number } | null = null
  let timer: ReturnType<typeof setTimeout> | undefined
  let retryMs = RETRY_MIN_MS
  let closed = false
  let settle: () => void
  const settled = new Promise<void>((resolve) => (settle = resolve))

  const set = (next: SessionState) => {
    state = next
    if (next.status !== 'loading') settle()
    listeners.forEach((listener) => listener())
  }

  const schedule = (ms: number) => {
    clearTimeout(timer)
    if (!closed) timer = setTimeout(() => void refresh(), ms)
  }

  const refresh = async () => {
    try {
      const grant = await ask(timeout)
      const expiresAt = Date.now() + grant.expires_in * 1000
      lastGrant = { grant, expiresAt }
      retryMs = RETRY_MIN_MS
      set({ status: 'ready', grant, expiresAt })
      schedule(Math.max(grant.expires_in * 1000 - REFRESH_BEFORE_MS, grant.expires_in * 500))
    } catch (err) {
      const error = err instanceof Error ? err.message : String(err)
      if (lastGrant && lastGrant.expiresAt > Date.now()) {
        // Still valid: keep using it and try again.
        set({ status: 'ready', ...lastGrant })
      } else {
        lastGrant = null
        set({ status: 'error', error })
      }
      schedule(retryMs)
      retryMs = Math.min(retryMs * 2, RETRY_MAX_MS)
    }
  }

  if (window.parent === window) set({ status: 'anonymous' })
  else void refresh()

  const currentToken = () => (state.status === 'ready' ? state.grant.token : null)
  const token = async () => {
    await settled
    return currentToken()
  }
  const authFetch = async (input: RequestInfo | URL, init?: RequestInit) => {
    const value = await token()
    if (!value) return fetch(input, init)
    const headers = new Headers(init?.headers)
    headers.set('Authorization', `Bearer ${value}`)
    return fetch(input, { ...init, headers })
  }

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    token,
    fetch: authFetch,
    frameHost() {
      return createFrameHost({
        mint: async (pkg) => {
          const res = await authFetch('/api/auth/package-token', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ package: pkg }),
          })
          if (!res.ok) {
            const data = (await res.json().catch(() => null)) as { error?: string } | null
            throw new Error(data?.error ?? `HTTP ${res.status}`)
          }
          return (await res.json()) as Grant
        },
      })
    },
    close() {
      closed = true
      clearTimeout(timer)
    },
  }
}

/** One request to the parent frame, answered by its frame host. */
function ask(timeout: number): Promise<Grant> {
  const id = crypto.randomUUID()
  return new Promise((resolve, reject) => {
    const done = () => {
      window.removeEventListener('message', onMessage)
      clearTimeout(timer)
    }
    const onMessage = (event: MessageEvent) => {
      if (
        event.source !== window.parent ||
        event.origin !== window.location.origin ||
        !isTokenResponse(event.data) ||
        event.data.id !== id
      ) {
        return
      }
      done()
      if (event.data.grant) resolve(event.data.grant)
      else reject(new Error(event.data.error))
    }
    const timer = setTimeout(() => {
      done()
      reject(new Error('the embedding frame did not answer'))
    }, timeout)
    window.addEventListener('message', onMessage)
    // Only to the system's origin: on another site's page the request goes nowhere.
    window.parent.postMessage({ type: TOKEN_REQUEST, id } satisfies TokenRequest, window.location.origin)
  })
}
