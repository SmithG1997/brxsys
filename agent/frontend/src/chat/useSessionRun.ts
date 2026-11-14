import { useCallback, useEffect, useRef, useState } from 'react'
import {
  addToReply,
  api,
  isToolResults,
  type ContentBlock,
  type ContextSize,
  type Message,
  type RunEvent,
  type SubagentState,
  type ToolResultBlock,
} from '../api'
import type { Approval } from './Conversation'

/** A run followed on this page. */
export type Live = {
  running: boolean
  /** The run compacts the session rather than answering; kept after it when it failed. */
  compacting: boolean
  /** The reply until it's stored; each reply of the run in turn. */
  reply: ContentBlock[]
  /** Why the last run failed. */
  error: string | null
  /** Why the run's last compaction by itself failed (the run went on without it). */
  compactError: string | null
  /** The tool call that waits for the user's approval. */
  approval: Approval | null
  /** The call that runs now; the reply's later calls wait their turn. */
  current: string | null
  /** Results of the reply's calls that finished, by call id, until they're stored. */
  results: Record<string, ToolResultBlock>
  /** The latest state of each subagent the run started, by session id; kept after it, for the
   * ones that ended with it. */
  subagents: Record<number, SubagentState>
  /** The newest message the last run knew of; a newer one makes its error out of date. */
  newest: number
}

export const NO_RESULTS: Record<string, ToolResultBlock> = {}
const NO_SUBAGENTS: Record<number, SubagentState> = {}

export const IDLE: Live = {
  running: false,
  compacting: false,
  reply: [],
  error: null,
  compactError: null,
  approval: null,
  current: null,
  results: NO_RESULTS,
  subagents: NO_SUBAGENTS,
  newest: 0,
}

type Loaded = { session: number; messages: Message[] | null; error: string | null }

/** What the page around the hook hears about the runs it follows. */
export type RunCallbacks = {
  /** A message the user wrote is stored. */
  onUserMessage?: (session: number) => void
  /** How full the session's context is now. */
  onUsage?: (session: number, context: ContextSize) => void
  /** A run followed here is over. */
  onEnd?: (session: number) => void
}

/**
 * A session's messages and its run, as a page shows them: loads the messages of the session
 * shown, follows its run while it goes on (also one started elsewhere, or before a reload), and
 * loads them again when the session changed elsewhere. Runs of other sessions followed here go on
 * when another one is shown; `runs` has them all.
 *
 * `running` and `updatedAt` are the session's, as the session list has them.
 */
export function useSessionRun(
  active: number | null,
  { running, updatedAt }: { running: boolean; updatedAt: string | undefined },
  callbacks: RunCallbacks = {},
) {
  /** The messages of the session they were loaded for. */
  const [loaded, setLoaded] = useState<Loaded | null>(null)
  /** Runs followed here, by session: the reply so far, and how the last one ended. */
  const [runs, setRuns] = useState<Record<number, Live>>({})
  /** Sessions whose run is being followed, so it's followed once. */
  const following = useRef(new Set<number>())
  const heard = useRef(callbacks)
  useEffect(() => {
    heard.current = callbacks
  })

  const current = active !== null && loaded?.session === active ? loaded : null
  const messages = active === null ? [] : (current?.messages ?? null)

  // Loads the messages of a session opened. Sending keeps `loaded` up to date, and a session
  // created here starts out loaded (empty, see `markLoaded`), so neither fetches.
  const loadedSession = loaded?.session
  useEffect(() => {
    if (active === null || active === loadedSession) return
    let cancelled = false
    api.messages(active).then(
      (messages) => !cancelled && setLoaded({ session: active, messages, error: null }),
      (err: unknown) =>
        !cancelled &&
        setLoaded({ session: active, messages: null, error: err instanceof Error ? err.message : String(err) }),
    )
    return () => {
      cancelled = true
    }
  }, [active, loadedSession])

  const updateRun = useCallback((session: number, change: (run: Live) => Live) => {
    setRuns((current) => ({ ...current, [session]: change(current[session] ?? IDLE) }))
  }, [])

  /** Adds a stored message to the session's, if they're the ones shown (and it isn't there yet). */
  const append = useCallback((session: number, message: Message) => {
    setLoaded((current) =>
      current?.session === session && current.messages && !current.messages.some((m) => m.id === message.id)
        ? { ...current, messages: [...current.messages, message] }
        : current,
    )
  }, [])

  /** The messages shown, for telling which ones a run knew about. */
  const shownMessages = useRef(loaded)
  useEffect(() => {
    shownMessages.current = loaded
  }, [loaded])

  /** Follows a run of the session to its end: the stored messages, and the reply as it comes. */
  const follow = useCallback(
    async (session: number, start: () => Promise<AsyncGenerator<RunEvent>>) => {
      if (following.current.has(session)) return
      following.current.add(session)
      const shown = shownMessages.current
      let newest = newestId(shown?.session === session ? (shown.messages ?? []) : [])
      updateRun(session, () => ({ ...IDLE, running: true }))
      try {
        for await (const event of await start()) {
          if (event.type === 'compacting') {
            updateRun(session, (run) => ({ ...run, compacting: true }))
          } else if (event.type === 'compacted') {
            updateRun(session, (run) => ({ ...run, compacting: false, compactError: event.error }))
          } else if (event.type === 'message') {
            newest = Math.max(newest, event.message.id)
            append(session, event.message)
            if (event.message.role === 'assistant') {
              // The reply is stored: it shows as a message now.
              updateRun(session, (run) => ({ ...run, reply: [] }))
            } else {
              // Stored results are in the messages now.
              updateRun(session, (run) => ({ ...run, results: NO_RESULTS, current: null }))
              if (!isToolResults(event.message)) heard.current.onUserMessage?.(session)
            }
          } else if (event.type === 'text' || event.type === 'thinking' || event.type === 'tool_use') {
            updateRun(session, (run) => ({ ...run, reply: addToReply(run.reply, event) }))
          } else if (event.type === 'approval') {
            updateRun(session, (run) => ({ ...run, approval: { id: event.id, reason: event.reason } }))
          } else if (event.type === 'tool_start') {
            updateRun(session, (run) => ({ ...run, current: event.id }))
          } else if (event.type === 'tool_result') {
            const result: ToolResultBlock = {
              type: 'tool_result',
              tool_use_id: event.id,
              content: event.content,
              is_error: event.is_error,
            }
            updateRun(session, (run) => ({
              ...run,
              current: run.current === event.id ? null : run.current,
              results: { ...run.results, [event.id]: result },
            }))
          } else if (event.type === 'answered') {
            updateRun(session, (run) => (run.approval?.id === event.id ? { ...run, approval: null } : run))
          } else if (event.type === 'subagent') {
            const state: SubagentState = {
              id: event.id,
              status: event.status,
              tool_calls: event.tool_calls,
              activity: event.activity ?? null,
              heard_at: Date.now(),
            }
            updateRun(session, (run) => {
              // An end heard again (e.g. after it was answered) keeps when it was first heard.
              const known = run.subagents[state.id]
              const kept = known && known.status === state.status ? { ...state, heard_at: known.heard_at } : state
              return { ...run, subagents: { ...run.subagents, [state.id]: kept } }
            })
          } else if (event.type === 'usage') {
            heard.current.onUsage?.(session, { used: event.used, window: event.window })
          } else if (event.type === 'error') {
            updateRun(session, (run) => ({ ...run, error: event.message }))
          }
        }
      } catch (err) {
        updateRun(session, (run) => ({ ...run, error: err instanceof Error ? err.message : String(err) }))
      } finally {
        following.current.delete(session)
        // What failed stays known, for how its error is shown, until a later run adds messages.
        updateRun(session, (run) => ({
          ...IDLE,
          error: run.error,
          compacting: run.error !== null && run.compacting,
          compactError: run.compactError,
          subagents: run.subagents,
          newest,
        }))
        heard.current.onEnd?.(session)
      }
    },
    [append, updateRun],
  )

  // A session opened while its run goes on (started elsewhere, or before the page was reloaded)
  // follows it from where it is.
  useEffect(() => {
    if (active !== null && running) void follow(active, () => api.follow(active))
  }, [active, running, follow])

  // A session open here that changed elsewhere loads its messages again, e.g. for a package's message
  // whose run was over before the list could show it running. A run followed meanwhile appends to
  // them, so both are kept.
  const seenUpdate = useRef<{ session: number; at: string } | null>(null)
  useEffect(() => {
    if (active === null || updatedAt === undefined || loadedSession !== active) return
    const seen = seenUpdate.current
    seenUpdate.current = { session: active, at: updatedAt }
    if (seen?.session !== active || seen.at === updatedAt) return
    let cancelled = false
    api.messages(active).then(
      (fetched) =>
        !cancelled &&
        setLoaded((current) =>
          current?.session === active && current.messages
            ? { ...current, messages: mergeMessages(current.messages, fetched) }
            : current,
        ),
      () => {},
    )
    return () => {
      cancelled = true
    }
  }, [active, updatedAt, loadedSession])

  /** Shows these messages for the session without loading them, e.g. none for one just created. */
  const markLoaded = useCallback((session: number, messages: Message[]) => {
    setLoaded({ session, messages, error: null })
  }, [])

  const run = active === null ? null : (runs[active] ?? null)
  // A failed run's error is out of date once a newer message is there: a later run, e.g. a package's
  // started while this page was elsewhere or before it could follow it, answered since.
  const outdated = !!run && !run.running && (messages ?? []).some((message) => message.id > run.newest)

  return { messages, error: current?.error ?? null, run, runs, outdated, follow, markLoaded }
}

/** The messages of both lists, once each, in the order they were stored. */
function mergeMessages(shown: Message[], fetched: Message[]): Message[] {
  const known = new Set(fetched.map((message) => message.id))
  return [...fetched, ...shown.filter((message) => !known.has(message.id))].sort((a, b) => a.id - b.id)
}

const newestId = (messages: Message[]) => messages.reduce((newest, message) => Math.max(newest, message.id), 0)
