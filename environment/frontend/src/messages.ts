// The messages a provider's iframe posts to this page (`window.parent.postMessage(message,
// location.origin)`). Both are on the system's origin; a message only counts when it comes from the
// iframe it's about, on that origin, and has a known `type`. The provider API crate's README
// documents them for providers.

const PREFIX = 'brxsys-environment:'

export type ProviderMessage =
  /** The create iframe made an environment: the modal closes and its page opens. */
  | { type: 'brxsys-environment:created'; name: string }
  /** The create iframe's Cancel: the modal closes. */
  | { type: 'brxsys-environment:cancel' }
  /** The environment changed (started, stopped, …): the page asks for the list again now. */
  | { type: 'brxsys-environment:changed'; name?: string }
  /** The detail iframe deleted the environment: back to the list. */
  | { type: 'brxsys-environment:deleted'; name: string }
  /** The iframe's content is this tall (in CSS pixels): for the create iframe, which the modal
   * sizes to it. */
  | { type: 'brxsys-environment:resize'; height: number }

/** An environment name, as the provider API has it (`valid_name`): anything else, e.g. `../x`, would
 * make the page's URLs go elsewhere. */
const NAME = /^[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$/

export const isName = (value: unknown): value is string => typeof value === 'string' && NAME.test(value)

/** The message, if `data` is one of the known ones with what it needs. */
export function parseMessage(data: unknown): ProviderMessage | null {
  if (typeof data !== 'object' || data === null) return null
  const message = data as Record<string, unknown>
  if (typeof message.type !== 'string' || !message.type.startsWith(PREFIX)) return null
  switch (message.type.slice(PREFIX.length)) {
    case 'created':
      return isName(message.name) ? { type: 'brxsys-environment:created', name: message.name } : null
    case 'cancel':
      return { type: 'brxsys-environment:cancel' }
    case 'changed':
      return {
        type: 'brxsys-environment:changed',
        name: isName(message.name) ? message.name : undefined,
      }
    case 'deleted':
      return isName(message.name) ? { type: 'brxsys-environment:deleted', name: message.name } : null
    case 'resize':
      return typeof message.height === 'number' && Number.isFinite(message.height) && message.height >= 0
        ? { type: 'brxsys-environment:resize', height: message.height }
        : null
    default:
      return null
  }
}

/** Whether a message event comes from `frame`, on this page's origin. */
export function isFrom(event: MessageEvent, frame: HTMLIFrameElement | null) {
  return !!frame && event.origin === window.location.origin && event.source === frame.contentWindow
}
