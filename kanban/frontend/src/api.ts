import { session } from './session'

export type Column = { id: number; name: string; position: number }

export type Card = {
  id: number
  column_id: number
  position: number
  title: string
  description: string
  created_by: string
  created_at: string
  updated_at: string
}

export type Snapshot = { columns: Column[]; cards: Card[] }

export type BoardEvent = {
  id: number
  card_id: number | null
  kind: 'created' | 'updated' | 'moved' | 'deleted'
  data: Record<string, unknown>
  actor: string
  at: string
}

/** Calls the backend as the signed-in user; paths are relative to wherever the app is served. */
async function request<T>(path: string, init?: RequestInit & { json?: unknown }): Promise<T> {
  const { json, ...rest } = init ?? {}
  const response = await session.fetch(`api/${path}`, {
    ...rest,
    headers: json === undefined ? rest.headers : { 'content-type': 'application/json', ...rest.headers },
    body: json === undefined ? rest.body : JSON.stringify(json),
  })
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `request failed (${response.status})`)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}

export const api = {
  board: () => request<Snapshot>('board'),
  events: (limit = 50) => request<BoardEvent[]>(`events?limit=${limit}`),
  createCard: (columnId: number, title: string, description = '') =>
    request<Card>('cards', { method: 'POST', json: { column_id: columnId, title, description } }),
  updateCard: (id: number, changes: { title?: string; description?: string }) =>
    request<Card>(`cards/${id}`, { method: 'PATCH', json: changes }),
  moveCard: (id: number, columnId: number, index: number) =>
    request<Card>(`cards/${id}/move`, { method: 'POST', json: { column_id: columnId, index } }),
  deleteCard: (id: number) => request<void>(`cards/${id}`, { method: 'DELETE' }),
}

export type StreamMessage =
  /** The stream is up: anything from now on comes through it. */
  | { type: 'ready' }
  | { type: 'event'; event: BoardEvent }
  /** Events were missed: reload. */
  | { type: 'resync' }

/**
 * Follows the board's events until `signal` aborts, reconnecting when the stream breaks off.
 * Every (re)connect starts with `ready`, so the caller reloads then and misses nothing.
 */
export async function watchBoard(
  onMessage: (message: StreamMessage) => void,
  onStatus: (live: boolean) => void,
  signal: AbortSignal,
) {
  let retryMs = 1000
  while (!signal.aborted) {
    try {
      const response = await session.fetch('api/events/stream', { signal })
      if (!response.ok || !response.body) throw new Error(`stream failed (${response.status})`)
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader()
      let buffer = ''
      for (;;) {
        const { value, done } = await reader.read()
        if (done) break
        buffer += value.replace(/\r\n/g, '\n')
        let end: number
        while ((end = buffer.indexOf('\n\n')) !== -1) {
          const block = buffer.slice(0, end)
          buffer = buffer.slice(end + 2)
          let type = ''
          const data: string[] = []
          for (const line of block.split('\n')) {
            if (line.startsWith('event:')) type = line.slice(6).trim()
            else if (line.startsWith('data:')) data.push(line.slice(5).replace(/^ /, ''))
          }
          if (type === 'ready') {
            retryMs = 1000
            onStatus(true)
            onMessage({ type: 'ready' })
          } else if (type === 'resync') onMessage({ type: 'resync' })
          else if (type === 'event') onMessage({ type: 'event', event: JSON.parse(data.join('\n')) })
        }
      }
    } catch {
      // Aborted, or the connection failed: retried below unless aborted.
    }
    if (signal.aborted) return
    onStatus(false)
    await new Promise((resolve) => setTimeout(resolve, retryMs))
    retryMs = Math.min(retryMs * 2, 30_000)
  }
}
