import { Button, cx } from '@brxsys/ui-kit'
import { CircleAlert, Clock, ShieldAlert, Wrench } from '@brxsys/ui-kit/icons'
import type { ToolResultBlock } from '../api'

/** Where a call is: it waits for the user's approval, runs now, waits its turn behind the calls
 * before it, has a result, or won't run (its run ended without one). */
export type CallState = 'waiting' | 'running' | 'queued' | 'finished' | 'not-run'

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
          {waiting ? (
            <ShieldAlert className="chat-tool-icon" aria-label="Waiting for approval" />
          ) : state === 'running' ? (
            <span className="bx-spinner chat-tool-icon" aria-label="Running" />
          ) : state === 'queued' ? (
            <Clock className="chat-tool-icon" aria-label="Not run yet" />
          ) : failed ? (
            <CircleAlert className="chat-tool-icon" aria-label="Failed" />
          ) : (
            <Wrench className="chat-tool-icon" aria-hidden />
          )}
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
      {waiting && (
        <div className="chat-approval">
          <p>{approval || 'Run this?'}</p>
          <div className="chat-approval-actions">
            <Button size="sm" onClick={() => onAnswer(false)}>
              Deny
            </Button>
            <Button size="sm" variant="primary" onClick={() => onAnswer(true)}>
              Approve
            </Button>
          </div>
        </div>
      )}
    </>
  )
}

/** The input in a line: what it's most about (a command, a path), else its text values. */
function summary(input: Record<string, unknown>): string {
  const vm = typeof input.vm === 'string' ? `${input.vm}: ` : ''
  const name = typeof input.name === 'string' ? input.name.trim() : ''
  for (const key of ['command', 'path', 'text']) {
    const value = input[key]
    if (typeof value === 'string' && value.trim()) {
      return vm + (name ? `${name}: ` : '') + value.trim().split('\n', 1)[0]
    }
  }
  if (name) return vm + name
  return Object.entries(input)
    .filter(([key]) => key !== 'approval')
    .map(([, value]) => value)
    .filter((value): value is string => typeof value === 'string' && value.trim() !== '')
    .join(' · ')
}
