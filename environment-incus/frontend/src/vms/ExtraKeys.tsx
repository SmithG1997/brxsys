import type { PointerEvent, MouseEvent } from 'react'
import { EXTRA_KEYS, type ExtraKey } from './keys'

/** Keeps the focus (and so the on-screen keyboard) where it is when a key is tapped. */
const keepFocus = (event: PointerEvent | MouseEvent) => event.preventDefault()

/** A row of the keys phone keyboards lack, above the keyboard. Ctrl is one-shot: it applies to the
 * next key, from this row or the keyboard, e.g. Ctrl then C sends ^C. */
export function ExtraKeys({
  ctrl,
  onCtrl,
  onKey,
}: {
  ctrl: boolean
  onCtrl: (ctrl: boolean) => void
  onKey: (key: ExtraKey) => void
}) {
  const button = (key: ExtraKey, label: string, name: string) => (
    <button
      key={key}
      type="button"
      className="extra-key"
      aria-label={name}
      onPointerDown={keepFocus}
      onMouseDown={keepFocus}
      onClick={() => onKey(key)}
    >
      {label}
    </button>
  )
  const [escape, tab, ...rest] = EXTRA_KEYS
  return (
    <div className="extra-keys" role="toolbar" aria-label="Extra keys">
      {button(escape.key, escape.label, escape.name)}
      {button(tab.key, tab.label, tab.name)}
      <button
        type="button"
        className="extra-key"
        aria-pressed={ctrl}
        onPointerDown={keepFocus}
        onMouseDown={keepFocus}
        onClick={() => onCtrl(!ctrl)}
      >
        Ctrl
      </button>
      {rest.map(({ key, label, name }) => button(key, label, name))}
    </div>
  )
}
