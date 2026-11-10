import { Banner, EmptyState, cx } from '@brxsys/ui-kit'
import { ChevronRight, Sparkle } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useRef, useState } from 'react'
import { messageText, type Message } from '../api'

export type ConversationProps = {
  /** null while loading; empty for a new session. */
  messages: Message[] | null
  error: string | null
  /** The user's message while its reply is on the way. */
  pending: string | null
  onSend: (text: string) => void
}

export function Conversation({ messages, error, pending, onSend }: ConversationProps) {
  const scroller = useRef<HTMLDivElement>(null)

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
      <Composer busy={pending !== null} onSend={onSend} />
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
function Composer({ busy, onSend }: { busy: boolean; onSend: (text: string) => void }) {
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
