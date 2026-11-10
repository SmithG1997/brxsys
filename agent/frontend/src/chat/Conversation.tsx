import { Banner, EmptyState, IconButton, cx } from '@brxsys/ui-kit'
import { ChevronRight, SlidersHorizontal, Sparkle } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { messageText, type Message } from '../api'

export type ConversationProps = {
  /** null while loading; empty for a new session. */
  messages: Message[] | null
  error: string | null
  /** The user's message while its reply is on the way. */
  pending: string | null
  onSend: (text: string) => void
  /** The session's settings (the model picker), in a bar above the composer that its settings
   * button opens. */
  settings?: ReactNode
}

export function Conversation({ messages, error, pending, onSend, settings }: ConversationProps) {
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
  }, [messages, pending])

  const empty = messages?.length === 0 && pending === null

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
        {messages?.map((message) => (
          <Bubble key={message.id} role={message.role} text={messageText(message)} />
        ))}
        {pending !== null && <Bubble role="user" text={pending} pending />}
      </div>
      {/* The settings bar floats over the end of the conversation, so opening it moves nothing. */}
      <div className="chat-input">
        {settings && settingsOpen && <div className="chat-settings">{settings}</div>}
        <Composer
          busy={pending !== null}
          onSend={onSend}
          settingsOpen={settings ? settingsOpen : undefined}
          onToggleSettings={toggleSettings}
        />
      </div>
    </section>
  )
}

function Bubble({ role, text, pending = false }: { role: Message['role']; text: string; pending?: boolean }) {
  return (
    <div className={cx('chat-bubble', `chat-bubble--${role}`, pending && 'chat-bubble--pending')}>
      {text}
    </div>
  )
}

/** Enter sends, Shift+Enter starts a new line; the box grows with the text. */
function Composer({
  busy,
  onSend,
  settingsOpen,
  onToggleSettings,
}: {
  busy: boolean
  onSend: (text: string) => void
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
        placeholder="Ask the agent to change something…"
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
      <button
        type="submit"
        className="chat-send"
        aria-label="Send"
        title="Send"
        disabled={busy || !text.trim()}
      >
        <ChevronRight />
      </button>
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
