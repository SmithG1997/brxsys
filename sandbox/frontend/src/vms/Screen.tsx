import RFB from '@novnc/novnc'
import { Button } from '@brxsys/ui-kit'
import { Keyboard } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'
import { errorMessage, socketUrl } from '../api'

type State = { state: 'connecting' } | { state: 'connected' } | { state: 'ended'; reason: string }

/** The VM's screen: QEMU's display as VNC, which the backend relays on a websocket to noVNC. It's
 * scaled to fit, and takes the keyboard and mouse when clicked. */
export function Screen({ name }: { name: string }) {
  const target = useRef<HTMLDivElement>(null)
  const rfb = useRef<RFB | null>(null)
  const [state, setState] = useState<State>({ state: 'connecting' })
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let closed = false
    socketUrl(`vms/${name}/screen`).then(
      (url) => {
        if (closed) return
        const client = new RFB(target.current!, url, { wsProtocols: ['binary'] })
        client.scaleViewport = true
        client.background = 'transparent'
        client.addEventListener('connect', () => setState({ state: 'connected' }))
        client.addEventListener('disconnect', (event) => {
          if (closed) return
          const { clean } = (event as CustomEvent<{ clean: boolean }>).detail
          setState({
            state: 'ended',
            reason: clean ? 'Disconnected.' : "Couldn't reach the screen.",
          })
        })
        rfb.current = client
      },
      (err: unknown) => setState({ state: 'ended', reason: errorMessage(err) }),
    )
    return () => {
      closed = true
      rfb.current?.disconnect()
      rfb.current = null
    }
  }, [name, attempt])

  return (
    <div className="screen">
      <div className="screen-toolbar">
        <Button
          size="sm"
          variant="ghost"
          icon={<Keyboard />}
          disabled={state.state !== 'connected'}
          onClick={() => rfb.current?.sendCtrlAltDel()}
        >
          Ctrl+Alt+Del
        </Button>
      </div>
      {/* noVNC's alone: it puts its canvas in it. */}
      <div className="screen-view" ref={target} />
      {state.state === 'connecting' && (
        <div className="screen-connecting">
          <span className="bx-spinner" aria-label="Connecting" />
        </div>
      )}
      {state.state === 'ended' && (
        <div className="terminal-ended">
          <span>{state.reason}</span>
          <Button
            size="sm"
            onClick={() => {
              setState({ state: 'connecting' })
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
