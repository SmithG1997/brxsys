import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { ViewerFile } from './files'
import { session } from './session'

export type Loaded<T> = { status: 'loading' } | { status: 'error'; error: unknown } | { status: 'ready'; value: T }

/** A file over the size its view takes. */
export class TooLargeError extends Error {
  /** The file's size, when the system said it. */
  size: number | null

  constructor(size: number | null) {
    super('too large')
    this.size = size
  }
}

/**
 * Runs `load` (again whenever `key` changes, or on `retry`), aborting it when it's no longer
 * wanted. `release` is called with each value once it's no longer shown.
 */
export function useLoad<T>(
  key: string,
  load: (signal: AbortSignal) => Promise<T>,
  release?: (value: T) => void,
): [Loaded<T>, () => void] {
  const [attempt, setAttempt] = useState(0)
  const [state, setState] = useState<{ key: string; attempt: number; loaded: Loaded<T> }>({
    key,
    attempt,
    loaded: { status: 'loading' },
  })

  // The latest `load` and `release`, for the effect below, which runs only when `key` changes.
  const latest = useRef({ load, release })
  useLayoutEffect(() => {
    latest.current = { load, release }
  })

  useEffect(() => {
    const { load, release } = latest.current
    const controller = new AbortController()
    let value: { current: T } | null = null
    let released = false
    load(controller.signal).then(
      (result) => {
        if (controller.signal.aborted) {
          release?.(result)
          return
        }
        value = { current: result }
        setState({ key, attempt, loaded: { status: 'ready', value: result } })
      },
      (error: unknown) => {
        if (!controller.signal.aborted) setState({ key, attempt, loaded: { status: 'error', error } })
      },
    )
    return () => {
      controller.abort()
      if (value && !released) {
        released = true
        release?.(value.current)
      }
    }
  }, [key, attempt])

  const retry = useCallback(() => setAttempt((n) => n + 1), [])
  // A result of an earlier key or attempt is still on its way out.
  const current = state.key === key && state.attempt === attempt ? state.loaded : { status: 'loading' as const }
  return [current, retry]
}

/**
 * The file's bytes, fetched with the user's token. With `maxBytes`, a larger file is refused
 * with a `TooLargeError` (by its `Content-Length` before the body is read, when it says).
 */
export async function fetchBlob(file: ViewerFile, signal: AbortSignal, maxBytes?: number): Promise<Blob> {
  const response = await session.fetch(file.src, { signal })
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  const length = Number(response.headers.get('content-length') ?? NaN)
  if (maxBytes !== undefined && length > maxBytes) {
    void response.body?.cancel().catch(() => {})
    throw new TooLargeError(length)
  }
  const blob = await response.blob()
  if (maxBytes !== undefined && blob.size > maxBytes) throw new TooLargeError(blob.size)
  // The file store's type can be generic; the opener's may be better.
  const type = blob.type && blob.type !== 'application/octet-stream' ? blob.type : (file.contentType ?? blob.type)
  return type === blob.type ? blob : blob.slice(0, blob.size, type)
}

/** The file's size from a `HEAD` with the user's token, or null when the system doesn't say. */
export async function fileSize(file: ViewerFile, signal: AbortSignal): Promise<number | null> {
  const response = await session.fetch(file.src, { method: 'HEAD', signal })
  const length = response.ok ? Number(response.headers.get('content-length') ?? NaN) : NaN
  return Number.isSafeInteger(length) && length >= 0 ? length : null
}

/**
 * A URL of this package that streams the file without a token (for `<video>`, `<audio>` and
 * downloads), from the backend's ticket.
 */
export async function streamUrl(file: ViewerFile, signal?: AbortSignal): Promise<string> {
  const response = await session.fetch('api/streams', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ src: file.src, name: file.name }),
    signal,
  })
  const data = (await response.json().catch(() => null)) as { url?: string; error?: string } | null
  if (!response.ok || !data?.url) throw new Error(data?.error ?? `HTTP ${response.status}`)
  return data.url
}

/** Downloads the file under its name, streamed by the backend: nothing is held in the page. */
export async function download(file: ViewerFile): Promise<void> {
  const url = await streamUrl(file)
  const link = document.createElement('a')
  link.href = `${url}?download=1`
  link.download = file.name
  link.rel = 'noopener'
  document.body.append(link)
  link.click()
  link.remove()
}

/** A readable message for an error of loading. */
export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}
