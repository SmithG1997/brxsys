import { TOKEN_RESPONSE, isTokenRequest, packageUrl, type Grant, type TokenResponse } from './protocol'

export type FrameHostOptions = {
  /** Mints a token for the current user inside `pkg`. */
  mint: (pkg: string) => Promise<Grant>
}

export type FrameHost = {
  /**
   * Answers the iframe's token requests with tokens for `pkg`. The package comes from here, never
   * from the iframe. Returns a function that stops answering it.
   */
  register: (iframe: HTMLIFrameElement, pkg: string) => () => void
  /** Stops answering every iframe. */
  dispose: () => void
}

/**
 * The embedding side of the token handshake, for anything that shows package pages in iframes:
 * the system's shell, or a package page embedding other packages' pages (a dashboard).
 *
 * Only registered iframes are answered, and only while they show a page of their package on this
 * origin: a frame that navigated elsewhere (another package, another site) gets no token.
 */
export function createFrameHost({ mint }: FrameHostOptions): FrameHost {
  const frames = new Map<HTMLIFrameElement, string>()

  const onMessage = (event: MessageEvent) => {
    if (!isTokenRequest(event.data) || event.origin !== window.location.origin) return
    const source = event.source as Window | null
    const iframe = [...frames.keys()].find((frame) => frame.contentWindow === source)
    if (!source || !iframe) return
    const pkg = frames.get(iframe)!
    const { id } = event.data
    const [port] = event.ports

    // On the request's port: a message posted to the frame's window after an await (the mint)
    // arrives in WebKit with the frame itself as its `source`, so the page couldn't tell it came
    // from here. The window is only for pages from before the port.
    const reply = (response: TokenResponse) => {
      if (port) port.postMessage(response)
      else source.postMessage(response, window.location.origin)
    }
    if (!showsPackage(source, pkg)) {
      reply({ type: TOKEN_RESPONSE, id, error: `the frame isn't showing ${pkg}` })
      return
    }
    mint(pkg).then(
      (grant) => reply({ type: TOKEN_RESPONSE, id, grant }),
      (err: unknown) =>
        reply({ type: TOKEN_RESPONSE, id, error: err instanceof Error ? err.message : String(err) }),
    )
  }

  window.addEventListener('message', onMessage)
  return {
    register(iframe, pkg) {
      frames.set(iframe, pkg)
      return () => {
        if (frames.get(iframe) === pkg) frames.delete(iframe)
      }
    },
    dispose() {
      window.removeEventListener('message', onMessage)
      frames.clear()
    },
  }
}

/** Whether the window shows a page of `pkg` on this origin; reading another origin's location throws. */
export function showsPackage(frame: Window, pkg: string): boolean {
  try {
    return (
      frame.location.origin === window.location.origin &&
      frame.location.pathname.startsWith(packageUrl(pkg))
    )
  } catch {
    return false
  }
}
