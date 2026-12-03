import type { OpenModalOptions } from '@brxsys/client'
import { session } from './session'

/** How a modal ended: with the page's result, dismissed by the user, or refused by the shell. */
export type Outcome = { kind: 'result'; result: unknown } | { kind: 'dismissed' } | { kind: 'error'; error: string }

/** Opens `url` in a shell modal and says how it ended. */
export async function open(url: string, options?: OpenModalOptions): Promise<Outcome> {
  try {
    const { result } = await session.openModal(url, options)
    return result === undefined ? { kind: 'dismissed' } : { kind: 'result', result }
  } catch (err) {
    return { kind: 'error', error: err instanceof Error ? err.message : String(err) }
  }
}

/** A page of this app, from its root (`/pkg/<name>/`), wherever the current page is in it. */
export function appUrl(path: string): string {
  const root = /^\/pkg\/[^/]+\//.exec(window.location.pathname)?.[0] ?? '/'
  return root + path
}
