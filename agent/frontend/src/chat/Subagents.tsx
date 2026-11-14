import { Button, Pill, cx } from '@brxsys/ui-kit'
import { Bot, Hourglass, ShieldAlert } from '@brxsys/ui-kit/icons'
import { useContext, useEffect, useState } from 'react'
import { ApiError, api, subagentStatus, type Message, type SubagentStatus, type ToolResultBlock } from '../api'
import { Markdown } from './Markdown'
import { SubagentsContext, isOver, liveState, parseStart, statusLabel, statusTone, type Context } from './subagentState'
import type { CallState } from './ToolCall'

/** What a subagent's own messages say: how many calls it made, its latest, and its answer. */
type Transcript = { toolCalls: number; activity: string | null; answer: string; lastAt: string | null }

function readTranscript(messages: Message[]): Transcript {
  let toolCalls = 0
  let activity: string | null = null
  let answer = ''
  for (const message of messages) {
    if (message.role !== 'assistant') continue
    const text = message.content
      .flatMap((block) => (block.type === 'text' ? [block.text] : []))
      .join('\n\n')
    if (text.trim()) answer = text
    for (const block of message.content) {
      if (block.type !== 'tool_use') continue
      toolCalls += 1
      activity = block.name
    }
  }
  return { toolCalls, activity, answer, lastAt: messages.at(-1)?.created_at ?? null }
}

/** A subagent's session, status and what its own messages say, from whatever knows best. */
function useSubagent(context: Context, id: number | null, call?: string) {
  const session = context.sessions.find(
    (session) => session.parent_id !== null && ((call && session.parent_call === call) || session.id === id),
  )
  const sessionId = id ?? session?.id ?? null
  const live = liveState(context.live, context.running, sessionId)
  const report = sessionId === null ? undefined : context.reports.get(sessionId)
  const listed = session ? subagentStatus(session) : null
  // Its messages answered that it's gone.
  const [gone, setGone] = useState<number | null>(null)
  const status: SubagentStatus =
    sessionId !== null && gone === sessionId
      ? 'deleted'
      : (live?.status ??
        // A session's end only shows in the list once it's asked again: a wait's report may know it first.
        (listed && listed !== 'running' && listed !== 'starting'
          ? listed
          : report && isOver(report.status)
            ? // Not in a list that's had the time to show it (the parent's run is over): deleted since.
              session || context.running
              ? report.status
              : 'deleted'
            : (listed ??
              (sessionId === null || context.running ? 'starting' : 'deleted'))))

  // Without the parent's run to tell how it goes, or once it told the end, its own messages do:
  // loaded again when it changes. They also tell an answer the wait hasn't returned yet.
  const [transcript, setTranscript] = useState<{ key: string; value: Transcript } | null>(null)
  const key = `${sessionId}:${status}:${session?.updated_at ?? ''}`
  const needed =
    sessionId !== null && (!live || isOver(live.status)) && status !== 'deleted' && status !== 'starting'
  useEffect(() => {
    if (!needed || sessionId === null) return
    let cancelled = false
    api.messages(sessionId).then(
      (messages) => !cancelled && setTranscript({ key, value: readTranscript(messages) }),
      (err: unknown) => !cancelled && err instanceof ApiError && err.status === 404 && setGone(sessionId),
    )
    return () => {
      cancelled = true
    }
  }, [needed, sessionId, key])
  const known = transcript?.value

  // When it ended: the list's time once it shows the end, or when the parent's run told it.
  const listedEnd =
    session && session.last_end !== null && session.last_end !== 'running' ? Date.parse(session.last_end_at ?? '') : NaN
  const endedAt = Number.isFinite(listedEnd)
    ? listedEnd
    : live && isOver(live.status) && live.heard_at !== undefined
      ? live.heard_at
      : Date.parse(known?.lastAt ?? session?.updated_at ?? '')

  return {
    session,
    id: sessionId,
    status,
    toolCalls: live?.tool_calls ?? known?.toolCalls ?? null,
    activity: live?.activity ?? known?.activity ?? null,
    answer: report?.report || known?.answer || '',
    error: report?.error ?? session?.last_error ?? null,
    endedAt,
  }
}

/** How long it ran: 45s, 3m 05s, 1h 02m. */
function formatElapsed(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000))
  if (seconds < 60) return `${seconds}s`
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return `${minutes}m ${String(seconds % 60).padStart(2, '0')}s`
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, '0')}m`
}

/** The current time, every second while `ticking`. */
function useClock(ticking: boolean) {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    if (!ticking) return
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [ticking])
  return now
}

/** How many lines of the answer show before it's opened. */
const ANSWER_PREVIEW_LINES = 3
const ANSWER_PREVIEW_CHARS = 280

/** A subagent that a reply started, in place of the call that started it: its title, model,
 * status, how long it's run and how many calls it's made, what it does now, its answer's start
 * once it's done, and the way to its whole conversation. Yellow while it waits for approval. */
export function SubagentCard({
  call,
  input,
  result,
}: {
  /** The start call's id: the subagent's session names it. */
  call: string
  input: Record<string, unknown>
  result: ToolResultBlock | null
}) {
  const context = useContext(SubagentsContext)!
  const started = parseStart(result)
  const subagent = useSubagent(context, started?.id ?? null, call)
  const [expanded, setExpanded] = useState(false)
  // Until the call has a result, there's no session yet.
  const status: SubagentStatus = result ? subagent.status : 'starting'
  const running = status === 'running' || status === 'waiting_for_approval' || status === 'starting'
  const now = useClock(running && subagent.session !== undefined)

  const title = typeof input.title === 'string' && input.title.trim() ? input.title.trim() : 'Subagent'
  const model =
    started?.model ?? subagent.session?.model ?? (typeof input.model === 'string' ? input.model : null)
  const effort = started?.effort ?? subagent.session?.effort ?? null
  const from = subagent.session ? Date.parse(subagent.session.created_at) : NaN
  // Once it's over, until it ended.
  const to = running ? now : subagent.endedAt
  const elapsed = Number.isFinite(from) && Number.isFinite(to) ? formatElapsed(to - from) : null
  const waiting = status === 'waiting_for_approval'
  const answer = isOver(status) ? subagent.answer.trim() : ''
  const long = answer.length > ANSWER_PREVIEW_CHARS || answer.split('\n').length > ANSWER_PREVIEW_LINES

  const meta = [
    model && (effort ? `${model} · ${effort}` : model),
    elapsed,
    subagent.toolCalls !== null && `${subagent.toolCalls} tool ${subagent.toolCalls === 1 ? 'call' : 'calls'}`,
  ].filter(Boolean)

  return (
    <article
      className={cx(
        'chat-subagent',
        waiting && 'chat-subagent--waiting',
        status === 'failed' && 'chat-subagent--failed',
      )}
      aria-label={`Subagent: ${title}`}
    >
      <div className="chat-subagent-head">
        {waiting ? (
          <ShieldAlert className="chat-subagent-icon" aria-hidden />
        ) : running ? (
          <span className="bx-spinner chat-subagent-icon" aria-hidden />
        ) : (
          <Bot className="chat-subagent-icon" aria-hidden />
        )}
        <span className="chat-subagent-title">{title}</span>
        <Pill tone={statusTone(status)} dot className="chat-subagent-status">
          {statusLabel(status)}
        </Pill>
      </div>
      {meta.length > 0 && <p className="chat-subagent-meta">{meta.join(' · ')}</p>}
      {running && subagent.activity && (
        <p className="chat-subagent-activity" title={subagent.activity}>
          {subagent.activity}
        </p>
      )}
      {waiting && <p className="chat-subagent-note">A tool call waits for your approval: open it to answer.</p>}
      {status === 'failed' && subagent.error && <p className="chat-subagent-error">{subagent.error}</p>}
      {answer &&
        (expanded ? (
          <div className="chat-subagent-answer chat-subagent-answer--open">
            <Markdown text={answer} />
          </div>
        ) : (
          <p className="chat-subagent-answer">{answer}</p>
        ))}
      <div className="chat-subagent-actions">
        {answer && long && (
          <Button size="sm" variant="ghost" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
            {expanded ? 'Show less' : 'Show all'}
          </Button>
        )}
        <Button
          size="sm"
          variant={waiting ? 'primary' : 'default'}
          disabled={subagent.id === null || status === 'deleted'}
          onClick={() => subagent.id !== null && context.onOpen(subagent.id)}
        >
          Open
        </Button>
      </div>
    </article>
  )
}

/** A call that waits for subagents, in a line: one chip for each, which opens it. */
export function SubagentWait({ ids, state }: { ids: number[]; state: CallState }) {
  const context = useContext(SubagentsContext)!
  const count = ids.length === 1 ? '1 subagent' : `${ids.length} subagents`
  const label =
    state === 'running' ? `Waiting for ${count}` : state === 'queued' ? `Will wait for ${count}` : `Waited for ${count}`
  return (
    <div className="chat-subagent-wait">
      <span className="chat-subagent-wait-label">
        {state === 'running' ? (
          <span className="bx-spinner chat-tool-icon" aria-hidden />
        ) : (
          <Hourglass className="chat-tool-icon" aria-hidden />
        )}
        {label}
      </span>
      <ul className="chat-subagent-chips">
        {ids.map((id) => (
          <li key={id}>
            <WaitChip id={id} context={context} />
          </li>
        ))}
      </ul>
    </div>
  )
}

function WaitChip({ id, context }: { id: number; context: Context }) {
  const subagent = useSubagent(context, id)
  const title = subagent.session?.title ?? context.titles.get(id) ?? `Subagent ${id}`
  return (
    <button
      type="button"
      className={cx('chat-subagent-chip', `bx-tone-${statusTone(subagent.status)}`)}
      disabled={subagent.status === 'deleted'}
      onClick={() => context.onOpen(id)}
      title={`${title}: ${statusLabel(subagent.status)}`}
    >
      <span className="chat-subagent-chip-title">{title}</span>
      <span className="chat-subagent-chip-status">{statusLabel(subagent.status)}</span>
    </button>
  )
}
