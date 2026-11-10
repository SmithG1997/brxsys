import { Banner, EmptyState, IconButton, cx } from '@brxsys/ui-kit'
import { ChevronRight, SlidersHorizontal, Sparkle, Square } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import {
  isToolResults,
  toolResults,
  type ContentBlock,
  type Message,
  type ToolResultBlock,
} from '../api'
import { Markdown } from './Markdown'
import { APPROVALS_LABELS } from './models'
import { ToolCall, type CallState } from './ToolCall'

export type ConversationProps = {
  /** null while loading; empty for a new session. */
  messages: Message[] | null
  error: string | null
  /** The user's message until it's stored. */
  pending: string | null
  /** The reply as it comes, until it's stored; null when there's no run. */
  reply: ContentBlock[] | null
  /** Why the last reply failed. */
  runError: string | null
  /** Whether a reply is on the way: sending waits, and the composer offers Stop. */
  running: boolean
  /** The tool call that waits for the user's approval. Sending a message declines it. */
  approval: Approval | null
  /** Results of the run's calls that finished, by call id, until they're stored. */
  liveResults: Record<string, ToolResultBlock>
  /** The call that runs now; calls of the run without a result and not running wait their turn. */
  current: string | null
  onSend: (text: string) => void
  onStop: () => void
  onAnswer: (call: string, approve: boolean) => void
  /** The session's settings (the model picker), in a bar above the composer that its settings
   * button opens. */
  settings?: ReactNode
}

export type Approval = { id: string; reason: string }

export function Conversation({
  messages,
  error,
  pending,
  reply,
  runError,
  running,
  approval,
  liveResults,
  current,
  onSend,
  onStop,
  onAnswer,
  settings,
}: ConversationProps) {
  const scroller = useRef<HTMLDivElement>(null)
  const [settingsOpen, setSettingsOpen] = useState(readSettingsOpen)
  const toggleSettings = () => {
    setSettingsOpen(!settingsOpen)
    writeSettingsOpen(!settingsOpen)
  }

  // Follow the conversation to its end as it grows.
  useLayoutEffect(() => {
    const element = scroller.current
    if (element) element.scrollTop = element.scrollHeight
  }, [messages, pending, reply, runError, approval, liveResults])

  const empty = messages?.length === 0 && pending === null && reply === null
  const results = useMemo(() => {
    const results = toolResults(messages ?? [])
    for (const [id, result] of Object.entries(liveResults)) results.set(id, result)
    return results
  }, [messages, liveResults])
  // Calls of the run that haven't given a result yet: they're running.
  const waiting = running && (messages ?? []).some((message) =>
    message.content.some((block) => block.type === 'tool_use' && !results.has(block.id)),
  )

  return (
    <section className="chat-main">
      <div className="chat-messages" ref={scroller}>
        {error && <Banner title="Couldn't load the messages">{error}</Banner>}
        {messages === null && !error && (
          <div className="chat-loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {empty && <EmptyState className="chat-empty" icon={<Sparkle />} title="New session" />}
        {messages?.map(
          (message) =>
            !isToolResults(message) && (
              <Blocks
                key={message.id}
                role={message.role}
                blocks={message.content}
                results={results}
                running={running}
                current={current}
                approval={approval}
                onAnswer={onAnswer}
              />
            ),
        )}
        {pending !== null && <Bubble role="user" text={pending} pending />}
        {reply && (reply.length > 0 || !waiting) && (
          <Blocks
            role="assistant"
            blocks={reply}
            results={results}
            running
            current={current}
            approval={approval}
            onAnswer={onAnswer}
            writing
          />
        )}
        {runError && (
          <Banner className="chat-run-error" title="The reply failed">
            {runError}
          </Banner>
        )}
      </div>
      {/* The settings bar floats over the end of the conversation, so opening it moves nothing. */}
      <div className="chat-input">
        {settings && settingsOpen && <div className="chat-settings">{settings}</div>}
        <Composer
          busy={pending !== null || (running && !approval)}
          running={running}
          answering={approval !== null}
          onSend={onSend}
          onStop={onStop}
          settingsOpen={settings ? settingsOpen : undefined}
          onToggleSettings={toggleSettings}
        />
      </div>
    </section>
  )
}

/** A message's blocks in order: reasoning folded away, text as bubbles, tool calls as rows. */
function Blocks({
  role,
  blocks,
  results,
  running,
  current,
  approval,
  onAnswer,
  writing = false,
}: {
  role: Message['role']
  blocks: ContentBlock[]
  results: Map<string, ToolResultBlock>
  /** The run goes on: calls without a result run now or wait their turn. */
  running: boolean
  current: string | null
  approval: Approval | null
  onAnswer: (call: string, approve: boolean) => void
  /** Still coming: the last text ends in a caret, or there are dots before the first block. */
  writing?: boolean
}) {
  const shown = blocks.filter((block) => block.type !== 'tool_result')
  if (writing && shown.length === 0) return <Bubble role={role} text="" writing />
  return (
    <>
      {shown.map((block, index) => {
        const last = writing && index === shown.length - 1
        if (block.type === 'text' && block.approvals) {
          return (
            <p key={index} className="chat-note">
              {/* A level that's gone shows by its name. */}
              Approvals: {APPROVALS_LABELS[block.approvals] ?? block.approvals}
            </p>
          )
        }
        if (block.type === 'text') {
          return <Bubble key={index} role={role} text={block.text} writing={last} />
        }
        if (block.type === 'thinking') {
          return <Bubble key={index} role={role} text="" thinking={block.thinking} />
        }
        if (block.type === 'tool_use') {
          const result = results.get(block.id) ?? null
          const state: CallState =
            approval?.id === block.id
              ? 'waiting'
              : result
                ? 'finished'
                : !running
                  ? 'not-run'
                  : current === block.id
                    ? 'running'
                    : 'queued'
          return (
            <ToolCall
              key={block.id}
              name={block.name}
              input={block.input}
              result={result}
              state={state}
              approval={approval?.id === block.id ? approval.reason : ''}
              onAnswer={(approve) => onAnswer(block.id, approve)}
            />
          )
        }
        return null
      })}
    </>
  )
}

function Bubble({
  role,
  text,
  thinking = '',
  pending = false,
  writing = false,
}: {
  role: Message['role']
  text: string
  /** Reasoning the provider showed, folded away above the text. */
  thinking?: string
  /** Not stored yet. */
  pending?: boolean
  /** Still coming: ends in a caret, or shows dots before the first word. */
  writing?: boolean
}) {
  return (
    <>
      {thinking && (
        <details className="chat-thinking">
          <summary>Thinking</summary>
          <p>{thinking}</p>
        </details>
      )}
      {(text || writing) && (
        <div
          className={cx(
            'chat-bubble',
            `chat-bubble--${role}`,
            pending && 'chat-bubble--pending',
            writing && 'chat-bubble--writing',
          )}
        >
          {!text ? (
            <span className="chat-dots" aria-label="Writing" />
          ) : role === 'assistant' ? (
            <Markdown text={text} />
          ) : (
            text
          )}
        </div>
      )}
    </>
  )
}

/** Enter sends, Shift+Enter starts a new line; the box grows with the text. */
function Composer({
  busy,
  running,
  answering,
  onSend,
  onStop,
  settingsOpen,
  onToggleSettings,
}: {
  /** Sending waits. */
  busy: boolean
  /** A reply is on the way: the send button stops it instead. */
  running: boolean
  /** A call waits for approval: what's typed declines it, so the button sends it. */
  answering: boolean
  onSend: (text: string) => void
  onStop: () => void
  /** Whether the settings bar is open; no settings button when undefined. */
  settingsOpen?: boolean
  onToggleSettings: () => void
}) {
  const [text, setText] = useState('')
  const input = useRef<HTMLTextAreaElement>(null)

  useLayoutEffect(() => {
    const element = input.current
    if (!element) return
    element.style.height = 'auto'
    element.style.height = `${element.scrollHeight}px`
  }, [text])

  const send = () => {
    const message = text.trim()
    if (!message || busy) return
    onSend(message)
    setText('')
  }

  return (
    <form
      className="chat-composer"
      onSubmit={(event) => {
        event.preventDefault()
        send()
      }}
      onClick={() => input.current?.focus()}
    >
      <Sparkle className="chat-composer-icon" aria-hidden />
      <textarea
        ref={input}
        className="chat-composer-input"
        rows={1}
        autoFocus
        placeholder={answering ? 'Or say what to do instead…' : 'Ask the agent to change something…'}
        aria-label="Message"
        value={text}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault()
            send()
          }
        }}
      />
      {settingsOpen !== undefined && (
        <IconButton
          variant="ghost"
          size="sm"
          className={cx('chat-settings-button', settingsOpen && 'chat-settings-button--open')}
          label="Settings"
          icon={<SlidersHorizontal />}
          aria-expanded={settingsOpen}
          onClick={(event) => {
            event.stopPropagation()
            onToggleSettings()
          }}
        />
      )}
      {running && !(answering && text.trim()) ? (
        <button
          type="button"
          className="chat-send"
          aria-label="Stop"
          title="Stop"
          onClick={(event) => {
            event.stopPropagation()
            onStop()
          }}
        >
          <Square />
        </button>
      ) : (
        <button
          type="submit"
          className="chat-send"
          aria-label="Send"
          title="Send"
          disabled={busy || !text.trim()}
        >
          <ChevronRight />
        </button>
      )}
    </form>
  )
}

const SETTINGS_KEY = 'agent.settings-open'

/** The bar stays open or closed across sessions and visits, on this browser. */
function readSettingsOpen() {
  try {
    return localStorage.getItem(SETTINGS_KEY) === '1'
  } catch {
    return false
  }
}

function writeSettingsOpen(open: boolean) {
  try {
    localStorage.setItem(SETTINGS_KEY, open ? '1' : '0')
  } catch {
    // Only for this visit.
  }
}
