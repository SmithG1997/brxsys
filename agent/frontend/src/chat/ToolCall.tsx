import { Button, cx } from '@brxsys/ui-kit'
import { CircleAlert, Clock, ShieldAlert, Wrench } from '@brxsys/ui-kit/icons'
import type { ToolResultBlock } from '../api'
import { summary, type CallState } from './calls'

/** A tool call of a reply, folded to one line: what it was called with, and what it gave. One that
 * waits for approval shows open, with why and the buttons to answer under it. */
export function ToolCall({
  name,
  input,
  result,
  state,
  approval,
  onAnswer,
}: {
  name: string
  input: Record<string, unknown>
  result: ToolResultBlock | null
  state: CallState
  /** Why it waits for the user's approval, while it does (may be empty). */
  approval: string
  onAnswer: (approve: boolean) => void
}) {
  const waiting = state === 'waiting'
  const failed = result?.is_error ?? false
  const output = result?.content
    .filter((block) => block.type === 'text')
    .map((block) => block.text)
    .join('\n\n')
  return (
    <>
      <details
        className={cx('chat-tool', failed && 'chat-tool--failed', waiting && 'chat-tool--waiting')}
        open={waiting || undefined}
      >
        <summary>
          <CallIcon state={state} failed={failed} />
          <span className="chat-tool-name">{name}</span>
          <span className="chat-tool-summary">{summary(input)}</span>
        </summary>
        <div className="chat-tool-body">
          <dl className="chat-tool-input">
            {/* The panel under it shows the reason while it waits. */}
            {Object.entries(input)
              .filter(([key]) => !(waiting && key === 'approval'))
              .map(([key, value]) => (
                <div key={key}>
                  <dt>{key}</dt>
                  <dd>{typeof value === 'string' ? value : JSON.stringify(value)}</dd>
                </div>
              ))}
          </dl>
          {result ? (
            <pre className="chat-tool-output">{output}</pre>
          ) : (
            state === 'not-run' && <p className="chat-tool-note">It didn't run.</p>
          )}
        </div>
      </details>
      {waiting && <ApprovalPanel reason={approval} onAnswer={onAnswer} />}
    </>
  )
}

/** A call's state as an icon: waiting for approval, running, waiting its turn, failed, or done. */
export function CallIcon({ state, failed }: { state: CallState; failed: boolean }) {
  return state === 'waiting' ? (
    <ShieldAlert className="chat-tool-icon" aria-label="Waiting for approval" />
  ) : state === 'running' ? (
    <span className="bx-spinner chat-tool-icon" aria-label="Running" />
  ) : state === 'queued' ? (
    <Clock className="chat-tool-icon" aria-label="Not run yet" />
  ) : failed ? (
    <CircleAlert className="chat-tool-icon" aria-label="Failed" />
  ) : (
    <Wrench className="chat-tool-icon" aria-hidden />
  )
}

/** Why a call waits for the user's approval, and the buttons to answer. */
export function ApprovalPanel({ reason, onAnswer }: { reason: string; onAnswer: (approve: boolean) => void }) {
  return (
    <div className="chat-approval">
      <p>{reason || 'Run this?'}</p>
      <div className="chat-approval-actions">
        <Button size="sm" onClick={() => onAnswer(false)}>
          Deny
        </Button>
        <Button size="sm" variant="primary" onClick={() => onAnswer(true)}>
          Approve
        </Button>
      </div>
    </div>
  )
}
