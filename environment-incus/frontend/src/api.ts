import { session } from './session'

export class ApiError extends Error {
  status: number

  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

/** Calls the backend at `api/<path>` as the signed-in user, sending and reading JSON. */
export async function api<T = void>(
  path: string,
  { method = 'GET', body }: { method?: string; body?: unknown } = {},
): Promise<T> {
  const response = await session.fetch(`api/${path}`, {
    method,
    headers: body === undefined ? undefined : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (!response.ok) {
    let message = `request failed (${response.status})`
    try {
      const data = (await response.json()) as { error?: string }
      if (data.error) message = data.error
    } catch {
      // Not JSON: keep the status.
    }
    throw new ApiError(response.status, message)
  }
  // Some answers have no body (204, or 201 for a snapshot): read the text, not the JSON.
  const text = await response.text()
  return (text ? JSON.parse(text) : undefined) as T
}

/** A websocket URL of the backend at `api/<path>`. Browsers can't set its headers, so the token
 * goes in the query, where the system takes it from. */
export async function socketUrl(path: string, params: Record<string, string | number> = {}) {
  const url = new URL(`api/${path}`, document.baseURI)
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
  for (const [key, value] of Object.entries(params)) url.searchParams.set(key, String(value))
  const token = await session.token()
  if (token) url.searchParams.set('token', token)
  return url.toString()
}

export function errorMessage(err: unknown) {
  return err instanceof Error ? err.message : String(err)
}
