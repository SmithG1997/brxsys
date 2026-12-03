import { createFrameHost, type FrameHost } from './host'
import { openModal, type OpenModalOptions } from './modal'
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
  /**
   * Asks the shell to open `url` (a page of a package on this origin) in a modal; resolves with the
   * modal page's result when it closes. Rejects when the shell refuses or there's no shell (the
   * page isn't embedded): then open the URL some other way, e.g. in a new tab.
   */
  openModal: (url: string, options?: OpenModalOptions) => Promise<{ result?: unknown }>
  /** Stops refreshing. */
  close: () => void
}

export type SessionOptions = {
  /** How long to wait for the parent's answer, in ms. */
  timeout?: number
}

const REFRESH_BEFORE_MS = 60_000
/** A token this close to its end isn't sent: a fresh one is waited for instead. */
const EXPIRY_MARGIN_MS = 5_000
const RETRY_MIN_MS = 1_000
const RETRY_MAX_MS = 30_000
/** After a fresh token was refused too, how long a refused call isn't retried with another one, in
 * ms: doubled each time that happens again, up to the most. */
const REFUSED_MIN_MS = 10_000
const REFUSED_MAX_MS = 60_000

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
  /** The request for a token under way, so several callers wait for the same one. */
  let asking: Promise<void> | null = null
  /** Until when calls don't wait for a token after asking failed: the scheduled retry asks. */
  let failedUntil = 0
  /** Until when a refused call isn't retried with a fresh token: the last fresh one was refused too
   * (the login is gone, or the backend refuses this user), and each retry would ask for one. */
  let refusedUntil = 0
  let refusedMs = 0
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

  const refresh = () => {
    asking ??= askAndKeep().finally(() => (asking = null))
    return asking
  }

  const askAndKeep = async () => {
    try {
      const grant = await ask(timeout)
      const expiresAt = Date.now() + grant.expires_in * 1000
      lastGrant = { grant, expiresAt }
      retryMs = RETRY_MIN_MS
      failedUntil = 0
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
      failedUntil = Date.now() + retryMs
      schedule(retryMs)
      retryMs = Math.min(retryMs * 2, RETRY_MAX_MS)
    }
  }

  /** Whether the token is gone, or ends within `margin` ms. */
  const expiring = (margin: number) => state.status !== 'ready' || state.expiresAt - Date.now() < margin

  // Timers are throttled in background tabs and frozen in suspended ones, so the refresh may not
  // have happened when the page comes back: ask then if the token is near its end or past it.
  const onReturn = (event: Event) => {
    if (closed || state.status === 'anonymous' || state.status === 'loading') return
    if (event.type === 'visibilitychange' && document.visibilityState !== 'visible') return
    if (event.type === 'pageshow' && !(event as PageTransitionEvent).persisted) return
    if (expiring(REFRESH_BEFORE_MS)) void refresh()
  }
  const listenForReturn = (listen: boolean) => {
    if (listen) {
      document.addEventListener('visibilitychange', onReturn)
      window.addEventListener('pageshow', onReturn)
      window.addEventListener('online', onReturn)
    } else {
      document.removeEventListener('visibilitychange', onReturn)
      window.removeEventListener('pageshow', onReturn)
      window.removeEventListener('online', onReturn)
    }
  }

  if (window.parent === window) set({ status: 'anonymous' })
  else {
    void refresh()
    listenForReturn(true)
  }

  const currentToken = () => (state.status === 'ready' ? state.grant.token : null)
  /** Whether a call may wait for a fresh token: not right after asking failed (each would wait out
   * the timeout). */
  const mayAsk = () => !closed && Date.now() >= failedUntil
  /** The token, waiting for a fresh one first when it has run out or is about to. */
  const token = async () => {
    await settled
    if (state.status === 'ready' && mayAsk() && expiring(EXPIRY_MARGIN_MS)) await refresh()
    return currentToken()
  }
  const send = (value: string | null, input: RequestInfo | URL, init?: RequestInit) => {
    if (!value) return fetch(input, init)
    const headers = new Headers(init?.headers)
    headers.set('Authorization', `Bearer ${value}`)
    return fetch(input, { ...init, headers })
  }
  const authFetch = async (input: RequestInfo | URL, init?: RequestInit) => {
    const value = await token()
    const response = await send(value, input, init)
    // Answered without refusing: tokens work again.
    if (response.status !== 401 && value) refusedUntil = refusedMs = 0
    // Refused: the token may have run out on the way (or the clock is off), or asking for one
    // failed, so once more with a fresh one. Not for bodies that can be read only once.
    if (
      response.status !== 401 ||
      state.status === 'anonymous' ||
      input instanceof Request ||
      init?.body instanceof ReadableStream
    ) {
      return response
    }
    // Right after fresh tokens were refused too, polls don't ask for a new one, but one that came
    // meanwhile (e.g. the scheduled refresh) is still tried. Changes (sending a message) are rare
    // and the user's own: they still ask.
    const changes = (init?.method ?? 'GET').toUpperCase() !== 'GET'
    if (mayAsk() && (changes || Date.now() >= refusedUntil)) await refresh()
    const fresh = currentToken()
    if (!fresh || fresh === value) return response
    void response.body?.cancel().catch(() => {})
    const retried = await send(fresh, input, init)
    if (retried.status === 401) {
      refusedMs = Math.min(Math.max(refusedMs * 2, REFUSED_MIN_MS), REFUSED_MAX_MS)
      refusedUntil = Date.now() + refusedMs
    } else refusedMs = 0
    return retried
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
    openModal,
    close() {
      closed = true
      clearTimeout(timer)
      listenForReturn(false)
    },
  }
}

/**
 * One request to the parent frame, answered by its frame host on the port sent along. Only the
 * parent gets that port, so an answer on it is the parent's, whatever `event.source` would say:
 * WebKit gives an answer posted to this window after the host's await this window as its source.
 */
function ask(timeout: number): Promise<Grant> {
  const id = crypto.randomUUID()
  const channel = new MessageChannel()
  return new Promise((resolve, reject) => {
    const done = () => {
      window.removeEventListener('message', onWindowMessage)
      channel.port1.close()
      clearTimeout(timer)
    }
    // The first answer for this request wins; any later one finds the port closed or is ignored.
    const answer = (data: unknown) => {
      if (!isTokenResponse(data) || data.id !== id) return
      done()
      if (data.grant) resolve(data.grant)
      else reject(new Error(data.error))
    }
    channel.port1.onmessage = (event: MessageEvent) => answer(event.data)
    // Hosts from before the port answer to this window instead: trusted only from the parent.
    const onWindowMessage = (event: MessageEvent) => {
      if (event.source !== window.parent || event.origin !== window.location.origin) return
      answer(event.data)
    }
    const timer = setTimeout(() => {
      done()
      reject(new Error('the embedding frame did not answer'))
    }, timeout)
    window.addEventListener('message', onWindowMessage)
    // Only to the system's origin: on another site's page the request (and its port) goes nowhere.
    window.parent.postMessage({ type: TOKEN_REQUEST, id } satisfies TokenRequest, window.location.origin, [
      channel.port2,
    ])
  })
}
