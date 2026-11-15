import { useCallback, useEffect, useRef, useState } from 'react'
import { errorMessage } from './api'

/**
 * Where the page is, kept in the hash (the shell keeps it in its URL):
 * `#/` the scripts, `#/runs` every run, `#/scripts/<name>` a script, `#/runs/<id>` a run.
 */
export type Route =
  | { page: 'scripts' }
  | { page: 'runs' }
  | { page: 'script'; name: string }
  | { page: 'run'; id: number }

export function parseRoute(hash: string): Route {
  const path = hash.replace(/^#\/?/, '')
  if (path === 'runs') return { page: 'runs' }
  const run = /^runs\/(\d+)$/.exec(path)
  if (run) return { page: 'run', id: Number(run[1]) }
  const script = /^scripts\/([^/]+)$/.exec(path)
  if (script) {
    try {
      return { page: 'script', name: decodeURIComponent(script[1]) }
    } catch {
      return { page: 'scripts' }
    }
  }
  return { page: 'scripts' }
}

export const scriptHref = (name: string) => `#/scripts/${encodeURIComponent(name)}`
export const runHref = (id: number) => `#/runs/${id}`

export function useRoute(): Route {
  const [route, setRoute] = useState(() => parseRoute(window.location.hash))
  useEffect(() => {
    const onChange = () => setRoute(parseRoute(window.location.hash))
    window.addEventListener('hashchange', onChange)
    return () => window.removeEventListener('hashchange', onChange)
  }, [])
  return route
}

export type Resource<T> = {
  data: T | null
  error: string | null
  /** Loads it again now. */
  reload: () => void
}

/**
 * Loads `load()` when `key` changes, and again after `poll(data)` ms while that's a number (e.g.
 * while a run goes on). Keeps the last data while reloading; a failure keeps it too and retries.
 */
export function useResource<T>(
  key: string,
  load: () => Promise<T>,
  poll?: (data: T) => number | null,
): Resource<T> {
  const [state, setState] = useState<{ key: string; data: T | null; error: string | null }>({
    key,
    data: null,
    error: null,
  })
  const [tick, setTick] = useState(0)
  const loadRef = useRef(load)
  const pollRef = useRef(poll)
  useEffect(() => {
    loadRef.current = load
    pollRef.current = poll
  })

  useEffect(() => {
    let cancelled = false
    let timer: number | undefined
    const run = async () => {
      let delay: number | null = null
      try {
        const data = await loadRef.current()
        if (cancelled) return
        setState({ key, data, error: null })
        delay = pollRef.current?.(data) ?? null
      } catch (error) {
        if (cancelled) return
        setState((current) => ({ key, data: current.key === key ? current.data : null, error: errorMessage(error) }))
        // Keep trying while polling: the package may be restarting.
        delay = pollRef.current ? 3000 : null
      }
      if (delay !== null && !cancelled) timer = window.setTimeout(run, delay)
    }
    void run()
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [key, tick])

  const reload = useCallback(() => setTick((tick) => tick + 1), [])
  const current = state.key === key
  return { data: current ? state.data : null, error: current ? state.error : null, reload }
}

/** The current time, updated every `ms` while `active`, for running durations. */
export function useNow(active: boolean, ms = 1000): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!active) return
    const timer = window.setInterval(() => setNow(Date.now()), ms)
    return () => window.clearInterval(timer)
  }, [active, ms])
  return now
}
