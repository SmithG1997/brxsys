import { useEffect, type RefObject } from 'react'

/**
 * Scrolls a row that scrolls sideways (e.g. the settings tabs on phones) so its current item,
 * `[aria-current="page"]`, is in view whenever `key` changes. Only the row scrolls, never the page,
 * and a row that fits as it is stays put.
 */
export function useScrollActiveIntoView(ref: RefObject<HTMLElement | null>, key: unknown) {
  useEffect(() => {
    const row = ref.current
    const item = row?.querySelector<HTMLElement>('[aria-current="page"]')
    if (!row || !item || row.scrollWidth <= row.clientWidth) return
    const rowBox = row.getBoundingClientRect()
    const itemBox = item.getBoundingClientRect()
    // The row's padding is room for the active item's shadow: keep the item inside it.
    const style = getComputedStyle(row)
    const start = rowBox.left + (parseFloat(style.paddingLeft) || 0)
    const end = rowBox.right - (parseFloat(style.paddingRight) || 0)
    if (itemBox.left < start) row.scrollLeft -= start - itemBox.left
    else if (itemBox.right > end) row.scrollLeft += itemBox.right - end
  }, [ref, key])
}
