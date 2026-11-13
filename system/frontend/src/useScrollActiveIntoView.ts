import { useEffect, type RefObject } from 'react'

/**
 * Scrolls a row that scrolls sideways (e.g. the settings tabs on phones) so its current item,
 * `[aria-current="page"]`, is in view: when `key` changes, when the row or its items change size
 * (a resize or rotation, fonts loading), and an item that gets keyboard focus. Only the row
 * scrolls, never the page, and a row that fits as it is stays put.
 */
export function useScrollActiveIntoView(ref: RefObject<HTMLElement | null>, key: unknown) {
  useEffect(() => {
    const row = ref.current
    if (!row) return

    const reveal = (item: HTMLElement | null) => {
      if (!item || row.scrollWidth <= row.clientWidth) return
      const rowBox = row.getBoundingClientRect()
      const itemBox = item.getBoundingClientRect()
      // The row's padding is room for the active item's shadow: keep the item inside it.
      const style = getComputedStyle(row)
      const start = rowBox.left + (parseFloat(style.paddingLeft) || 0)
      const end = rowBox.right - (parseFloat(style.paddingRight) || 0)
      // Whole pixels, rounded outwards: WebKit drops the fraction of scrollLeft, which would
      // leave the item a pixel short.
      if (itemBox.left < start) row.scrollLeft -= Math.ceil(start - itemBox.left)
      else if (itemBox.right > end) row.scrollLeft += Math.ceil(itemBox.right - end)
    }
    const revealCurrent = () => reveal(row.querySelector<HTMLElement>('[aria-current="page"]'))

    revealCurrent()
    const observer = new ResizeObserver(revealCurrent)
    observer.observe(row)
    for (const item of row.children) observer.observe(item)

    // Chromium doesn't scroll a focused item of an overflowing row into view by itself.
    const onFocus = (event: FocusEvent) => {
      if (event.target instanceof HTMLElement && event.target !== row) reveal(event.target)
    }
    row.addEventListener('focusin', onFocus)
    return () => {
      observer.disconnect()
      row.removeEventListener('focusin', onFocus)
    }
  }, [ref, key])
}
