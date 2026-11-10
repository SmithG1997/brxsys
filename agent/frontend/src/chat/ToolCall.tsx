import { cx } from '@brxsys/ui-kit'
import { CircleAlert, Wrench } from '@brxsys/ui-kit/icons'
import type { ToolResultBlock } from '../api'

/** A tool call of a reply, folded to one line: what it was called with, and what it gave. */
export function ToolCall({
  name,
  input,
  result,
  running,
}: {
  name: string
  input: Record<string, unknown>
  result: ToolResultBlock | null
  /** The run goes on, so a call without a result is still running. */
  running: boolean
}) {
  const failed = result?.is_error ?? false
  const output = result?.content
    .filter((block) => block.type === 'text')
    .map((block) => block.text)
    .join('\n\n')
  return (
    <details className={cx('chat-tool', failed && 'chat-tool--failed')}>
      <summary>
        {!result && running ? (
          <span className="bx-spinner chat-tool-icon" aria-label="Running" />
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
          {Object.entries(input).map(([key, value]) => (
            <div key={key}>
              <dt>{key}</dt>
              <dd>{typeof value === 'string' ? value : JSON.stringify(value)}</dd>
            </div>
          ))}
        </dl>
        {result ? (
          <pre className="chat-tool-output">{output}</pre>
        ) : (
          !running && <p className="chat-tool-note">It didn't run.</p>
        )}
      </div>
    </details>
  )
}

/** The input in a line: what it's most about (a command, a path), else its text values. */
function summary(input: Record<string, unknown>): string {
  const vm = typeof input.vm === 'string' ? `${input.vm}: ` : ''
  for (const key of ['command', 'path', 'text']) {
    const value = input[key]
    if (typeof value === 'string' && value.trim()) return vm + value.trim().split('\n', 1)[0]
  }
  return Object.values(input)
    .filter((value): value is string => typeof value === 'string' && value.trim() !== '')
    .join(' · ')
}
