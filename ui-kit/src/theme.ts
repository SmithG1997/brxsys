import { useSyncExternalStore } from 'react'

export type Theme = 'light' | 'dark'

const STORAGE_KEY = 'brxsys.theme'
const listeners = new Set<() => void>()

function readStored(): Theme | null {
  try {
    const value = localStorage.getItem(STORAGE_KEY)
    return value === 'light' || value === 'dark' ? value : null
  } catch {
    return null
  }
}

function systemTheme(): Theme {
  return window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
}

let current: Theme = readStored() ?? systemTheme()
document.documentElement.dataset.theme = current

/** Applies a theme to the page by flipping data-theme on <html>, and remembers it unless `persist` is false. */
export function setTheme(theme: Theme, { persist = true } = {}) {
  current = theme
  document.documentElement.dataset.theme = theme
  if (persist) {
    try {
      localStorage.setItem(STORAGE_KEY, theme)
    } catch {
      // Still applied for this page load.
    }
  }
  listeners.forEach((listener) => listener())
}

export function getTheme(): Theme {
  return current
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

/** The active theme and a setter; every caller shares the same state. */
export function useTheme(): [Theme, (theme: Theme) => void] {
  const theme = useSyncExternalStore(subscribe, getTheme)
  return [theme, setTheme]
}
