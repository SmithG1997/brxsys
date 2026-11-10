import { session } from './session'

export type Folder = {
  id: number
  parent_id: number | null
  name: string
  created_at: string
}

export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max'

/** A model provider that answered with models; `id` is its package. */
export type Provider = {
  id: string
  name: string
  /** A dev tunnel rather than an installed package. */
  dev: boolean
  models: Model[]
}

export type Model = {
  id: string
  name: string
  /** Lowest first; empty when the model has none. */
  efforts: Effort[]
  default_effort: Effort | null
}

/** What a session talks to. */
export type ModelChoice = { provider: string; model: string; effort: Effort | null }

export type Session = {
  id: number
  folder_id: number | null
  title: string
  /** Unset until chosen. */
  provider: string | null
  model: string | null
  effort: Effort | null
  created_at: string
  /** When the last message came. */
  updated_at: string
}

export type ContentBlock = { type: 'text'; text: string } | { type: string; [key: string]: unknown }

export type Message = {
  id: number
  role: 'user' | 'assistant'
  content: ContentBlock[]
  created_at: string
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
  folders: () => request<Folder[]>('folders'),
  createFolder: (name: string, parentId: number | null) =>
    request<Folder>('folders', { method: 'POST', json: { name, parent_id: parentId } }),
  updateFolder: (id: number, changes: { name?: string; parent_id?: number | null }) =>
    request<Folder>(`folders/${id}`, { method: 'PATCH', json: changes }),
  deleteFolder: (id: number) => request<void>(`folders/${id}`, { method: 'DELETE' }),

  sessions: () => request<Session[]>('sessions'),
  createSession: (title: string, folderId: number | null, model: ModelChoice | null) =>
    request<Session>('sessions', { method: 'POST', json: { title, folder_id: folderId, ...model } }),
  updateSession: (
    id: number,
    changes: { title?: string; folder_id?: number | null } | ModelChoice,
  ) =>
    request<Session>(`sessions/${id}`, { method: 'PATCH', json: changes }),
  deleteSession: (id: number) => request<void>(`sessions/${id}`, { method: 'DELETE' }),

  /** The providers that can answer now; none when they can't be asked. */
  providers: () => request<Provider[]>('providers').catch(() => [] as Provider[]),

  messages: (sessionId: number) => request<Message[]>(`sessions/${sessionId}/messages`),
  send: (sessionId: number, text: string) =>
    request<{ session: Session; messages: Message[] }>(`sessions/${sessionId}/messages`, {
      method: 'POST',
      json: { text },
    }),
}

/** The text of a message's text blocks. */
export function messageText(message: Pick<Message, 'content'>): string {
  return message.content
    .filter((block): block is { type: 'text'; text: string } => block.type === 'text')
    .map((block) => block.text)
    .join('\n\n')
}
