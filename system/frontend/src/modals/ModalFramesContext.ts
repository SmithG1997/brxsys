import { createContext, useContext } from 'react'

/** The frames the shell shows package pages in, which may ask the modal host for modals. */
export type ModalFrames = {
  /** Lets `iframe`, while it shows a page of `pkg`, open modals. Returns what takes that back, and
   * closes the modals it opened. */
  register: (iframe: HTMLIFrameElement, pkg: string) => () => void
}

export const ModalFramesContext = createContext<ModalFrames | null>(null)

/** The modal host's frame registry; null outside it. */
export function useModalFrames() {
  return useContext(ModalFramesContext)
}
