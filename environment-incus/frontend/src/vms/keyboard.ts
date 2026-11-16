import { useEffect, useState, type RefObject } from 'react'

/** The windows from this one up to the top: the app runs in the system's frame, and the on-screen
 * keyboard changes the top window's visual viewport, not the frame's. Same-origin only. */
function windows(): Window[] {
  const chain: Window[] = [window]
  try {
    let current: Window = window
    while (current !== current.parent && current.frameElement) {
      current = current.parent
      chain.push(current)
    }
  } catch {
    // A cross-origin parent: what's below it is all we can see.
  }
  return chain
}

/** How much of the element's bottom is under the on-screen keyboard (or otherwise out of the
 * visible viewport), in px. Zero where the keyboard resizes the page (Chrome with
 * `interactive-widget=resizes-content`); iOS lays it over the page instead. */
export function hiddenBottom(element: HTMLElement): number {
  let bottom = element.getBoundingClientRect().bottom
  let visible = Infinity
  let current: Window = window
  try {
    for (;;) {
      const viewport = current.visualViewport
      visible = Math.min(
        visible,
        viewport ? viewport.offsetTop + viewport.height : current.innerHeight,
      )
      const frame = current.frameElement
      if (!frame || current === current.parent) break
      const offset = frame.getBoundingClientRect().top + frame.clientTop
      bottom += offset
      visible += offset
      current = current.parent
    }
  } catch {
    // A cross-origin parent: go by what was seen so far.
  }
  return Math.max(0, Math.round(bottom - visible))
}

/** `hiddenBottom` of the element, following the visual viewports and the window's size. */
export function useHiddenBottom(ref: RefObject<HTMLElement | null>, enabled: boolean): number {
  const [hidden, setHidden] = useState(0)

  useEffect(() => {
    if (!enabled) return
    let frame = 0
    const update = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => {
        if (ref.current) setHidden(hiddenBottom(ref.current))
      })
    }
    const targets: EventTarget[] = []
    for (const win of windows()) {
      targets.push(win)
      if (win.visualViewport) targets.push(win.visualViewport)
    }
    for (const target of targets) {
      target.addEventListener('resize', update)
      target.addEventListener('scroll', update)
    }
    update()
    return () => {
      cancelAnimationFrame(frame)
      for (const target of targets) {
        target.removeEventListener('resize', update)
        target.removeEventListener('scroll', update)
      }
    }
  }, [ref, enabled])

  return enabled ? hidden : 0
}
