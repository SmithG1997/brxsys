// The part of noVNC's RFB client the app uses; noVNC ships no types.
declare module '@novnc/novnc' {
  export type RfbOptions = {
    shared?: boolean
    credentials?: { username?: string; password?: string; target?: string }
    wsProtocols?: string[]
  }

  export default class RFB extends EventTarget {
    constructor(target: HTMLElement, url: string | WebSocket, options?: RfbOptions)
    /** Scales the remote screen to fit the target. */
    scaleViewport: boolean
    /** Asks the server to resize its screen to the target. */
    resizeSession: boolean
    background: string
    focusOnClick: boolean
    disconnect(): void
    sendCtrlAltDel(): void
    focus(options?: FocusOptions): void
  }
}
