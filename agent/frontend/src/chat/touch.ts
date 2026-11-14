import { useSyncExternalStore } from 'react'

/** Phones and tablets without a mouse or trackpad: the main pointer is a finger, and no fine
 * pointer is attached. A tablet with a mouse counts as a desktop. */
const COARSE = '(pointer: coarse)'
const FINE = '(any-pointer: fine)'

function queries(): MediaQueryList[] {
  if (typeof window === 'undefined' || !window.matchMedia) return []
  return [window.matchMedia(COARSE), window.matchMedia(FINE)]
}

function subscribe(onChange: () => void): () => void {
  const lists = queries()
  for (const list of lists) list.addEventListener('change', onChange)
  return () => {
    for (const list of lists) list.removeEventListener('change', onChange)
  }
}

/** Whether typing happens on an on-screen keyboard (no Shift for a new line). */
export function isTouchOnly(): boolean {
  const [coarse, fine] = queries()
  return !!coarse && coarse.matches && !fine.matches
}

/** `isTouchOnly`, following a mouse or keyboard being attached or removed. */
export function useTouchOnly(): boolean {
  return useSyncExternalStore(subscribe, isTouchOnly, () => false)
}
