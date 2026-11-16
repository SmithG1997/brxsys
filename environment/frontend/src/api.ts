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
  if (response.status === 202 || response.status === 204) return undefined as T
  return (await response.json()) as T
}

export function errorMessage(err: unknown) {
  return err instanceof Error ? err.message : String(err)
}
