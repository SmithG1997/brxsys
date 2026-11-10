import { Button } from '@brxsys/ui-kit'
import { FitAddon } from '@xterm/addon-fit'
import { Terminal as XTerm } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { useEffect, useRef, useState } from 'react'
import { errorMessage, socketUrl } from '../api'

/** Dark in both themes, as terminals are. */
const THEME = {
  background: '#14141b',
  foreground: '#e6e6ef',
  cursor: '#e6e6ef',
  selectionBackground: '#3b3b52',
}

/** A root shell in the VM. The backend runs it through Incus; this is xterm.js on its websocket:
 * binary messages both ways, and a text message for each resize. */
export function Terminal({ name }: { name: string }) {
  const screen = useRef<HTMLDivElement>(null)
  const [ended, setEnded] = useState<string | null>(null)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    const term = new XTerm({
      cursorBlink: true,
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue('--bx-font-mono'),
      fontSize: 13,
      theme: THEME,
    })
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.open(screen.current!)
    fit.fit()
    term.focus()

    let socket: WebSocket | null = null
    let closed = false
    const send = (data: string | Uint8Array<ArrayBuffer>) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(data)
    }
    socketUrl(`vms/${name}/terminal`, { cols: term.cols, rows: term.rows }).then(
      (url) => {
        if (closed) return
        socket = new WebSocket(url)
        socket.binaryType = 'arraybuffer'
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
    const input = term.onData((data) => send(encoder.encode(data)))
    const resize = term.onResize(({ cols, rows }) =>
      send(JSON.stringify({ type: 'resize', cols, rows })),
    )
    const observer = new ResizeObserver(() => fit.fit())
    observer.observe(screen.current!)

    return () => {
      closed = true
      observer.disconnect()
      input.dispose()
      resize.dispose()
      socket?.close()
      term.dispose()
    }
  }, [name, attempt])

  return (
    <div className="terminal">
      <div className="terminal-screen" ref={screen} />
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
