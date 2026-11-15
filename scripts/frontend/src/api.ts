import type { Tone } from '@brxsys/ui-kit'
import { session } from './session'

export type RunStatus = 'queued' | 'running' | 'succeeded' | 'failed' | 'timed_out' | 'stopped'

/** A JSON Schema, as far as the run form reads it. */
export type Schema = {
  type?: string | string[]
  title?: string
  description?: string
  enum?: unknown[]
  default?: unknown
  properties?: Record<string, Schema>
  required?: string[]
  [key: string]: unknown
}

/** A script's or a schedule's last run, in short. */
export type LastRun = {
  id: number
  status: RunStatus
  error: string | null
  created_at: string
  started_at: string | null
  ended_at: string | null
}

/** A script as `GET api/scripts` lists it: runnable, or with what's wrong with it. */
export type Script = {
  name: string
  description?: string
  image?: string
  build?: string
  command?: string | string[]
  parameters?: Schema
  timeout_s?: number
  error?: string
  last_run?: LastRun
  /** When one of its schedules runs it next. */
  next_run_at?: string
}

export type Run = {
  id: number
  script: string
  status: RunStatus
  params: unknown
  exit_code: number | null
  error: string | null
  /** Only on a single run. */
  output?: string
  output_truncated: boolean
  user_id: number | null
  username: string
  /** api, tool, schedule or kanban. */
  source: string
  source_ref: string | null
  created_at: string
  started_at: string | null
  ended_at: string | null
}

export type Schedule = {
  id: number
  script: string
  cron: string
  timezone: string
  params: unknown
  enabled: boolean
  note: string
  user_id: number | null
  username: string
  next_run_at: string | null
  last_run: LastRun | null
  last_skipped_at: string | null
  created_at: string
  updated_at: string
}

export type FileEntry = { path: string; size: number }
export type Listing = { files: FileEntry[]; truncated: boolean }
export type FileView = { path: string; size: number; content?: string; truncated: boolean; binary: boolean }

/** An error answer of the API, with its message. */
export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

/** Calls the package's API (`api/<path>`) and returns the JSON answer; throws an `ApiError`. */
export async function api<T>(path: string, init?: { method?: string; body?: unknown }): Promise<T> {
  let response: Response
  try {
    response = await session.fetch(`api/${path}`, {
      method: init?.method ?? 'GET',
      headers: init?.body === undefined ? undefined : { 'Content-Type': 'application/json' },
      body: init?.body === undefined ? undefined : JSON.stringify(init.body),
    })
  } catch {
    throw new ApiError(0, "Couldn't reach the scripts package.")
  }
  if (!response.ok) {
    let message = `The request failed (${response.status}).`
    try {
      const body = (await response.json()) as { error?: unknown }
      if (typeof body.error === 'string' && body.error) message = body.error
    } catch {
      // Not JSON: keep the generic message.
    }
    throw new ApiError(response.status, message)
  }
  if (response.status === 204) return undefined as T
  return (await response.json()) as T
}

export const errorMessage = (error: unknown) => (error instanceof Error ? error.message : String(error))

/** Whether the run may still change. */
export const isLive = (status: RunStatus) => status === 'queued' || status === 'running'

/** Polls a list of runs: every 2 s while one of them goes on, every 10 s otherwise for new ones. */
export const runsPoll = (runs: Run[]) => (runs.some((run) => isLive(run.status)) ? 2000 : 10_000)

export const STATUS_TONE: Record<RunStatus, Tone> = {
  queued: 'neutral',
  running: 'blue',
  succeeded: 'green',
  failed: 'rose',
  timed_out: 'rose',
  stopped: 'peach',
}

export const STATUS_LABEL: Record<RunStatus, string> = {
  queued: 'Queued',
  running: 'Running',
  succeeded: 'Succeeded',
  failed: 'Failed',
  timed_out: 'Timed out',
  stopped: 'Stopped',
}

/** A time for people: the date and time in the browser's time zone. */
export function formatTime(time: string | null | undefined): string {
  if (!time) return '—'
  return new Date(time).toLocaleString(undefined, {
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  })
}

/** How long a run took, or has taken so far. */
export function formatDuration(start: string | null, end: string | null, now = Date.now()): string {
  if (!start) return '—'
  const ms = Math.max(0, (end ? new Date(end).getTime() : now) - new Date(start).getTime())
  const seconds = Math.round(ms / 1000)
  if (seconds < 60) return seconds === 0 && ms > 0 ? `${(ms / 1000).toFixed(1)} s` : `${seconds} s`
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return `${minutes} min ${seconds % 60} s`
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

/** When something is due, for people: "in 5 min", "in 3 hours", then the date. */
export function formatTimeUntil(time: string, now = Date.now()): string {
  const ms = new Date(time).getTime() - now
  if (ms < 60_000) return 'in under a minute'
  const minutes = Math.round(ms / 60_000)
  if (minutes < 60) return `in ${minutes} min`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `in ${hours} hour${hours === 1 ? '' : 's'}`
  const days = Math.round(hours / 24)
  if (days < 7) return `in ${days} day${days === 1 ? '' : 's'}`
  return `on ${formatTime(time)}`
}

/** Where a run came from, for people. */
export function sourceLabel(run: Pick<Run, 'source' | 'source_ref'>): string {
  switch (run.source) {
    case 'api':
      return 'Started by hand'
    case 'tool':
      return 'Agent'
    case 'schedule':
      return run.source_ref ? `Schedule #${run.source_ref}` : 'Schedule'
    case 'kanban':
      return run.source_ref ? `Kanban step #${run.source_ref}` : 'Kanban'
    default:
      return run.source_ref ? `${run.source} (${run.source_ref})` : run.source
  }
}
