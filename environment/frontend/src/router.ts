import { useSyncExternalStore } from 'react'

// A tiny History API router for the app's few routes. Routes are paths from where the system serves
// the app, which the page's <base> says (the backend, or the dev server, sets it): /environments/dev is
// /pkg/environment/environments/dev. The system's shell follows the URL, so it shows the right place.

const NAVIGATE_EVENT = 'environment:navigate'

/** Where the app is served, ending with a slash. */
const ROOT = new URL(document.baseURI).pathname

function subscribe(onChange: () => void) {
  window.addEventListener('popstate', onChange)
  window.addEventListener(NAVIGATE_EVENT, onChange)
  return () => {
    window.removeEventListener('popstate', onChange)
    window.removeEventListener(NAVIGATE_EVENT, onChange)
  }
}

/** What `navigate` gave the current history entry. */
export function routeState(): Record<string, unknown> | null {
  const state: unknown = window.history.state
  return typeof state === 'object' && state !== null ? (state as Record<string, unknown>) : null
}

function currentRoute() {
  const { pathname, search } = window.location
  return (pathname.startsWith(ROOT) ? `/${pathname.slice(ROOT.length)}` : pathname) + search
}

/** The current route with its query, e.g. `/environments/dev`; re-renders on navigation and on back/forward. */
export function useRoute(): string {
  return useSyncExternalStore(subscribe, currentRoute)
}

/** Goes to `route`; `state` goes along in the history entry (see `routeState`). */
export function navigate(route: string, state: Record<string, unknown> | null = null) {
  if (route === currentRoute()) return
  window.history.pushState(state, '', ROOT + route.replace(/^\//, ''))
  window.dispatchEvent(new Event(NAVIGATE_EVENT))
}
