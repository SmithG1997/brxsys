// What this app's pages tell the environment core's page, which shows them in iframes (the create
// form in its *New environment* modal, an environment's page as the content of its own). The
// provider API's README (environment/provider-api) documents the messages.

type Message =
  | { type: 'brxsys-environment:created'; name: string }
  | { type: 'brxsys-environment:cancel' }
  | { type: 'brxsys-environment:resize'; height: number }
  | { type: 'brxsys-environment:changed'; name?: string }
  | { type: 'brxsys-environment:deleted'; name: string }

/** Whether the page is in a frame (the core's page) rather than opened on its own. */
export const framed = window.parent !== window

export function tellCore(message: Message) {
  if (framed) window.parent.postMessage(message, window.location.origin)
}

/** Tells the core's page how tall the page is whenever that changes, so its modal fits the form.
 * The body is measured, not the document, which is never shorter than the iframe. Returns the
 * cleanup. */
export function reportHeight(): () => void {
  if (!framed) return () => {}
  const observer = new ResizeObserver(() =>
    tellCore({ type: 'brxsys-environment:resize', height: document.body.scrollHeight }),
  )
  observer.observe(document.body)
  return () => observer.disconnect()
}
