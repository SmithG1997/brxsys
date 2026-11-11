import { cx } from '@brxsys/ui-kit'
import { useEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react'

type Props = {
  /** The button's accessible name. */
  label: string
  /** What the button shows. */
  button: ReactNode
  buttonClassName?: string
  /** The items; `close` closes the menu. */
  children: (close: () => void) => ReactNode
  /** Which edge of the button the menu lines up with. */
  align?: 'left' | 'right'
}

/** A button opening a menu below it. Clicking outside or Escape closes it. */
export function Menu({ label, button, buttonClassName, children, align = 'right' }: Props) {
  const [open, setOpen] = useState(false)
  const root = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false)
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation()
        setOpen(false)
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [open])

  return (
    <div className="menu" ref={root}>
      <button
        type="button"
        className={cx(buttonClassName, open && 'menu-button--open')}
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {button}
      </button>
      {open && (
        <div className={cx('menu-popover', `menu-popover--${align}`)} role="menu" aria-label={label}>
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  )
}

/** An item of a menu: a leading mark, its label, and what goes at the end (a badge, a check). */
export function MenuItem({
  lead,
  end,
  selected,
  className,
  children,
  ...props
}: ComponentProps<'button'> & { lead?: ReactNode; end?: ReactNode; selected?: boolean }) {
  return (
    <button
      type="button"
      role="menuitemradio"
      aria-checked={selected ?? false}
      className={cx('menu-item', selected && 'menu-item--selected', className)}
      {...props}
    >
      {lead}
      <span className="menu-item-label">{children}</span>
      {end}
    </button>
  )
}
