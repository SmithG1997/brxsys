import { Button } from '@brxsys/ui-kit'
import { FitAddon } from '@xterm/addon-fit'
import { Terminal as XTerm } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { useEffect, useRef, useState } from 'react'
import { errorMessage, socketUrl } from '../api'
import { PHONE_MEDIA, TOUCH_MEDIA, useMedia } from '../media'
import { ExtraKeys } from './ExtraKeys'
import { useHiddenBottom } from './keyboard'
import { ctrlChar, terminalKey, type ExtraKey } from './keys'

/** Dark in both themes, as terminals are. */
const THEME = {
  background: '#14141b',
  foreground: '#e6e6ef',
  cursor: '#e6e6ef',
  selectionBackground: '#3b3b52',
}

/** A little smaller on phones, so `top` and `ls -la` get about 50 columns at 375px. */
const fontSizeFor = (phone: boolean) => (phone ? 12 : 13)

/** A root login shell on the machine. The backend runs it over SSH; this is xterm.js on its
 * websocket: binary messages both ways, and a text message for each resize.
 *
 * On phones and touch screens it also has a row of the keys their keyboards lack, scrolls back by
 * dragging, and keeps clear of the on-screen keyboard where that's laid over the page (iOS). */
export function Terminal({ name }: { name: string }) {
  const box = useRef<HTMLDivElement>(null)
  const screen = useRef<HTMLDivElement>(null)
  const terminal = useRef<{ term: XTerm; fit: FitAddon } | null>(null)
  const [ended, setEnded] = useState<string | null>(null)
  const [attempt, setAttempt] = useState(0)
  const phone = useMedia(PHONE_MEDIA)
  const touch = useMedia(TOUCH_MEDIA)
  // One-shot Ctrl from the keys row: the ref for the input handler, the state for the button.
  const ctrlHeld = useRef(false)
  const [ctrl, setCtrl] = useState(false)
  const hidden = useHiddenBottom(box, touch)

  useEffect(() => {
    const element = screen.current!
    const term = new XTerm({
      cursorBlink: true,
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue('--bx-font-mono'),
      fontSize: fontSizeFor(window.matchMedia(PHONE_MEDIA).matches),
      theme: THEME,
    })
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.open(element)
    fit.fit()
    // Not on touch screens: there the keyboard would cover half the terminal before it's wanted.
    if (!window.matchMedia(TOUCH_MEDIA).matches) term.focus()
    terminal.current = { term, fit }

    let socket: WebSocket | null = null
    let closed = false
    const send = (data: string | Uint8Array<ArrayBuffer>) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(data)
    }
    socketUrl(`machines/${name}/terminal`, { cols: term.cols, rows: term.rows }).then(
      (url) => {
        if (closed) return
        socket = new WebSocket(url)
        socket.binaryType = 'arraybuffer'
        // The size in the URL is from before the socket opened: a refit since then (the mono font
        // coming in, a rotation) was dropped by send(), so tell the shell the size as it is now.
        socket.onopen = () => {
          send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }))
        }
        socket.onmessage = (event: MessageEvent<ArrayBuffer | string>) => {
          if (typeof event.data !== 'string') {
            term.write(new Uint8Array(event.data))
            return
          }
          const message = JSON.parse(event.data) as { type: string; message?: string }
          if (message.type === 'error') setEnded(message.message ?? 'It broke off.')
        }
        socket.onclose = () => {
          if (!closed) setEnded((reason) => reason ?? 'The session ended.')
        }
      },
      (err: unknown) => setEnded(errorMessage(err)),
    )

    const encoder = new TextEncoder()
    const input = term.onData((data) => {
      if (ctrlHeld.current) {
        ctrlHeld.current = false
        setCtrl(false)
        data = ctrlChar(data) ?? data
      }
      send(encoder.encode(data))
    })
    const resize = term.onResize(({ cols, rows }) =>
      send(JSON.stringify({ type: 'resize', cols, rows })),
    )
    const refit = () => fit.fit()
    const observer = new ResizeObserver(refit)
    observer.observe(element)
    window.addEventListener('orientationchange', refit)
    window.visualViewport?.addEventListener('resize', refit)
    // xterm.js measures its cells once, when it opens: on a page opened right at the terminal the
    // mono font is still loading then, and the cells come out a fallback's width (54 columns of
    // squeezed text at 375px instead of 47). Measure again once the font is in; xterm only does
    // that when the font changes, hence the round trip. It's best-effort: when the font can't load
    // (offline, blocked), the cells already have the fallback's width and the sizes match.
    void document.fonts
      .load(`${term.options.fontSize}px ${term.options.fontFamily}`)
      .then(() => {
        if (closed) return
        const fontFamily = term.options.fontFamily
        term.options.fontFamily = 'monospace'
        term.options.fontFamily = fontFamily
        fit.fit()
      })
      .catch(() => {})

    // Scrolling back by dragging a finger, which xterm.js doesn't do. In full-screen programs
    // (the alternate screen: less, top, editors) a drag sends arrow keys instead, as a wheel does.
    let lastY: number | null = null
    let dragged = 0
    const touchStart = (event: TouchEvent) => {
      lastY = event.touches.length === 1 ? event.touches[0].clientY : null
      dragged = 0
    }
    const touchMove = (event: TouchEvent) => {
      if (lastY === null || event.touches.length !== 1) return
      event.preventDefault()
      const y = event.touches[0].clientY
      dragged += y - lastY
      lastY = y
      const rowHeight = (element.querySelector('.xterm-screen')?.clientHeight ?? 0) / term.rows
      if (!(rowHeight > 0)) return
      const lines = Math.trunc(dragged / rowHeight)
      if (lines === 0) return
      dragged -= lines * rowHeight
      if (term.buffer.active.type === 'normal') {
        term.scrollLines(-lines)
      } else {
        const key = terminalKey(lines > 0 ? 'ArrowUp' : 'ArrowDown', false, term.modes.applicationCursorKeysMode)
        send(encoder.encode(key.repeat(Math.abs(lines))))
      }
    }
    const touchEnd = () => {
      lastY = null
    }
    element.addEventListener('touchstart', touchStart, { passive: true })
    element.addEventListener('touchmove', touchMove, { passive: false })
    element.addEventListener('touchend', touchEnd)
    element.addEventListener('touchcancel', touchEnd)

    return () => {
      closed = true
      terminal.current = null
      observer.disconnect()
      window.removeEventListener('orientationchange', refit)
      window.visualViewport?.removeEventListener('resize', refit)
      element.removeEventListener('touchstart', touchStart)
      element.removeEventListener('touchmove', touchMove)
      element.removeEventListener('touchend', touchEnd)
      element.removeEventListener('touchcancel', touchEnd)
      input.dispose()
      resize.dispose()
      socket?.close()
      term.dispose()
    }
  }, [name, attempt])

  // A rotation or a resized frame can cross the phone breakpoint.
  useEffect(() => {
    const current = terminal.current
    if (!current) return
    current.term.options.fontSize = fontSizeFor(phone)
    current.fit.fit()
  }, [phone, attempt])

  const holdCtrl = (held: boolean) => {
    ctrlHeld.current = held
    setCtrl(held)
    terminal.current?.term.focus()
  }

  const extraKey = (key: ExtraKey) => {
    const current = terminal.current
    if (!current) return
    const data = terminalKey(key, ctrlHeld.current, current.term.modes.applicationCursorKeysMode)
    ctrlHeld.current = false
    setCtrl(false)
    // As typed: it goes through onData, and scrolls the terminal to the prompt.
    current.term.input(data)
    current.term.focus()
  }

  return (
    <div
      className="terminal"
      ref={box}
      style={hidden > 0 ? { paddingBottom: hidden } : undefined}
    >
      {/* A tap focuses xterm's hidden textarea, which opens the on-screen keyboard. */}
      <div
        className="terminal-screen"
        ref={screen}
        onClick={() => terminal.current?.term.focus()}
      />
      {touch && <ExtraKeys ctrl={ctrl} onCtrl={holdCtrl} onKey={extraKey} />}
      {ended && (
        <div className="terminal-ended">
          <span>{ended}</span>
          <Button
            size="sm"
            onClick={() => {
              setEnded(null)
              setAttempt((count) => count + 1)
            }}
          >
            Reconnect
          </Button>
        </div>
      )}
    </div>
  )
}
