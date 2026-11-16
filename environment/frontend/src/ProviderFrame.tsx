import { packageUrl } from '@brxsys/client'
import { useEffect, useRef, type CSSProperties } from 'react'
import { isFrom, parseMessage, type ProviderMessage } from './messages'
import { frameHost } from './session'

type ProviderFrameProps = {
  /** The provider's package. */
  provider: string
  /** The page's path in it, e.g. `/create`. */
  path: string
  title: string
  className?: string
  style?: CSSProperties
  onMessage?: (message: ProviderMessage) => void
}

/**
 * A provider's page (its create form, an environment's detail) in an iframe. The page gets the
 * signed-in user's token for its own package from here (the frame host answers it for that
 * package only, see @brxsys/client), and tells this page what happened by `postMessage`.
 */
export function ProviderFrame({ provider, path, title, className, style, onMessage }: ProviderFrameProps) {
  const frame = useRef<HTMLIFrameElement>(null)
  const handler = useRef(onMessage)
  useEffect(() => {
    handler.current = onMessage
  })

  useEffect(() => frameHost.register(frame.current!, provider), [provider])

  useEffect(() => {
    const listen = (event: MessageEvent) => {
      if (!isFrom(event, frame.current)) return
      const message = parseMessage(event.data)
      if (message) handler.current?.(message)
    }
    window.addEventListener('message', listen)
    return () => window.removeEventListener('message', listen)
  }, [])

  return <iframe ref={frame} className={className} style={style} title={title} src={packageUrl(provider, path)} />
}
