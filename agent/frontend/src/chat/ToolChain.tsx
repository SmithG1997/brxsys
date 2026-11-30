import { cx } from '@brxsys/ui-kit'
import { ChevronDown, Wrench } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import type { ToolResultBlock, ToolUseBlock } from '../api'
import type { ChainEntry } from './chains'
import { callState, imageCount, resultImages, summary, visibleCall, type CallState } from './calls'
import { ApprovalPanel, CallIcon, ToolCall } from './ToolCall'

type Call = ChainEntry & { block: ToolUseBlock }

/**
 * Tool calls in a row, in one row: while the run goes on it shows one call at a time, and a call
 * that starts slides in from below as the one before slides up and out; once it's over, how many
 * calls there were. A failed call shows like any other, and the failures are counted. A call that
 * waits for approval stays the one shown until it's answered, with the panel to answer it under
 * the row. The row's button opens the list of all its calls (and the reasoning between them), each
 * a `ToolCall`, and closes it again. Its rows have a fixed height, so sliding never moves the
 * conversation.
 */
export function ToolChain({
  entries,
  live,
  results,
  current,
  approval,
  onAnswer,
}: {
  entries: ChainEntry[]
  /** More calls may come: it shows where it is rather than how many calls it made. */
  live: boolean
  results: Map<string, ToolResultBlock>
  current: string | null
  approval: { id: string; reason: string } | null
  onAnswer: (call: string, approve: boolean) => void
}) {
  const calls = entries.filter((entry): entry is Call => entry.block.type === 'tool_use')
  const states = calls.map((call) => callState(call.block, results, call.running, current, approval))
  const failures = calls.filter((call) => results.get(call.block.id)?.is_error).length
  const images = calls.reduce((sum, call) => sum + resultImages(results.get(call.block.id)).length, 0)
  const shown = visibleCall(states)
  const visible = calls[shown]
  const waiting = states[shown] === 'waiting'
  const going = live || waiting
  /** Between its calls, with none running: the reply's dots don't show under it, so it says it's
   * still at work itself. */
  const between = live && !waiting && !states.includes('running')

  const [expanded, setExpanded] = useState(false)
  /** The call shown last, and the one sliding out (null when none does). A chain that starts while
   * the run goes on has its first call shown as it was before it was a chain, so its second one
   * slides in over it. */
  const [last, setLast] = useState(() =>
    going && calls.length === 2 && shown === 1 ? calls[0].block.id : visible.block.id,
  )
  const [leaving, setLeaving] = useState<string | null>(null)
  if (last !== visible.block.id) {
    setLast(visible.block.id)
    setLeaving(!expanded && going && !reducedMotion() ? last : null)
  }
  const out = leaving === null ? undefined : calls.find((call) => call.block.id === leaving)

  const failed = failures > 0 && <span className="chat-chain-failed">{failures} failed</span>
  const total = `${calls.length} tool calls`
  const pictures = images > 0 && <span className="chat-tool-image-count">{imageCount(images)}</span>

  return (
    <>
      <div
        className={cx(
          'chat-chain',
          expanded && 'chat-chain--open',
          // Scrolled to by a subagent's panel opened to answer it (see `revealApproval`).
          !expanded && waiting && 'chat-tool--waiting',
        )}
      >
        <button
          type="button"
          className="chat-chain-toggle"
          aria-expanded={expanded}
          aria-label={
            !expanded && going
              ? `Tool calls: ${shown + 1} of ${calls.length}, ${visible.block.name}${failures ? `, ${failures} failed` : ''}`
              : `${total}${images ? `, ${imageCount(images)}` : ''}${failures ? `, ${failures} failed` : ''}`
          }
          onClick={() => {
            setExpanded(!expanded)
            // A slide cut short by opening it doesn't play again when it's closed.
            setLeaving(null)
          }}
        >
          <span className="chat-chain-viewport">
            {expanded || !going ? (
              <span className="chat-chain-line">
                {live ? (
                  <span className="bx-spinner chat-tool-icon" aria-label="Running" />
                ) : (
                  <Wrench className="chat-tool-icon" aria-hidden />
                )}
                <span className="chat-tool-name">{total}</span>
                {pictures && <span className="chat-chain-sep">·</span>}
                {pictures}
                {failed && <span className="chat-chain-sep">·</span>}
                {failed}
              </span>
            ) : (
              <>
                {out && (
                  <ChainLine
                    key={out.block.id}
                    call={out}
                    state={states[calls.indexOf(out)]}
                    failed={results.get(out.block.id)?.is_error ?? false}
                    className="chat-chain-line--out"
                    onDone={() => setLeaving(null)}
                  />
                )}
                <ChainLine
                  key={visible.block.id}
                  call={visible}
                  state={states[shown]}
                  failed={results.get(visible.block.id)?.is_error ?? false}
                  className={out && 'chat-chain-line--in'}
                />
              </>
            )}
          </span>
          {!expanded && going && (
            <span className="chat-chain-count">
              {between && <span className="bx-spinner chat-chain-busy" aria-label="Working" />}
              <span>
                {shown + 1} / {calls.length}
              </span>
              {failed && <span className="chat-chain-sep">·</span>}
              {failed}
            </span>
          )}
          <ChevronDown className="chat-chain-chevron" aria-hidden />
        </button>
        {expanded && (
          <div className="chat-chain-list">
            {entries.map((entry) => {
              if (entry.block.type === 'thinking') {
                return (
                  <details key={entry.key} className="chat-thinking">
                    <summary>Thinking</summary>
                    <p>{entry.block.thinking}</p>
                  </details>
                )
              }
              const block = entry.block
              const state = states[calls.findIndex((call) => call.block.id === block.id)]
              return (
                <ToolCall
                  key={entry.key}
                  name={block.name}
                  input={block.input}
                  result={results.get(block.id) ?? null}
                  state={state}
                  approval={state === 'waiting' && approval ? approval.reason : ''}
                  onAnswer={(approve) => onAnswer(block.id, approve)}
                />
              )
            })}
          </div>
        )}
      </div>
      {!expanded && waiting && approval && (
        <ApprovalPanel reason={approval.reason} onAnswer={(approve) => onAnswer(visible.block.id, approve)} />
      )}
    </>
  )
}

/** One call in the row: its state, its tool, and what it was called with, in a line. */
function ChainLine({
  call,
  state,
  failed,
  className,
  onDone,
}: {
  call: Call
  state: CallState
  failed: boolean
  className?: string | false
  /** It slides out: called once it's out. */
  onDone?: () => void
}) {
  return (
    <span
      className={cx('chat-chain-line', failed && 'chat-chain-line--failed', className)}
      aria-hidden={onDone ? true : undefined}
      onAnimationEnd={(event) => {
        if (event.target === event.currentTarget) onDone?.()
      }}
    >
      <CallIcon state={state} failed={failed} />
      <span className="chat-tool-name">{call.block.name}</span>
      <span className="chat-tool-summary">{summary(call.block.input)}</span>
    </span>
  )
}

function reducedMotion(): boolean {
  return typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
}
