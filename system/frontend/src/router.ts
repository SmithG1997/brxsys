import { useSyncExternalStore } from 'react'

// A tiny History API router: a handful of pages don't need a routing library.

const NAVIGATE_EVENT = 'brxsys:navigate'

function subscribe(onChange: () => void) {
  window.addEventListener('popstate', onChange)
  window.addEventListener(NAVIGATE_EVENT, onChange)
  return () => {
    window.removeEventListener('popstate', onChange)
    window.removeEventListener(NAVIGATE_EVENT, onChange)
  }
}

/** The current path; re-renders on navigation and on back/forward. */
export function usePath(): string {
  return useSyncExternalStore(subscribe, () => window.location.pathname)
}

function currentUrl() {
  const { pathname, search, hash } = window.location
  return pathname + search + hash
}

/** The current path with its query and fragment, e.g. for a page that hands them on. */
export function useUrl(): string {
  return useSyncExternalStore(subscribe, currentUrl)
}

/** Goes to `path`, which may have a query and a fragment. */
export function navigate(path: string, { replace = false } = {}) {
  if (path === currentUrl()) return
  if (replace) window.history.replaceState(null, '', path)
  else window.history.pushState(null, '', path)
  window.dispatchEvent(new Event(NAVIGATE_EVENT))
}
