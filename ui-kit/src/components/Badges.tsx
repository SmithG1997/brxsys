import { Sparkle } from 'lucide-react'
import type { ComponentProps, CSSProperties, ReactNode } from 'react'
import { cx } from '../cx'
import { toneClass, type Tone } from '../tone'

export type PillProps = ComponentProps<'span'> & {
  tone?: Tone
  /** Leading status dot, as in "● Running". */
  dot?: boolean
}

/** A small status label. */
export function Pill({ tone = 'neutral', dot = false, className, ...props }: PillProps) {
  return <span className={cx('bx-pill', toneClass(tone), dot && 'bx-pill--dot', className)} {...props} />
}

export type ChipProps = ComponentProps<'button'> & {
  selected?: boolean
  icon?: ReactNode
  count?: ReactNode
  /** `sm` for filters, `md` for view tabs with icons. */
  size?: 'sm' | 'md'
}

/** A selectable filter or tab. Group them in `ChipGroup`. */
export function Chip({
  selected = false,
  icon,
  count,
  size = 'sm',
  type = 'button',
  className,
  children,
  ...props
}: ChipProps) {
  return (
    <button
      type={type}
      aria-pressed={selected}
      className={cx('bx-chip', size === 'md' && 'bx-chip--md', className)}
      {...props}
    >
      {icon}
      {children}
      {count !== undefined && <span className="bx-chip-count">{count}</span>}
    </button>
  )
}

export function ChipGroup({ className, ...props }: ComponentProps<'div'>) {
  return <div role="group" className={cx('bx-chips', className)} {...props} />
}

/** Top-level page switcher. Router links can use the `bx-nav-item` class directly. */
export type NavProps = ComponentProps<'nav'> & {
  /** `vertical` stacks the items, e.g. a side menu of sections. */
  orientation?: 'horizontal' | 'vertical'
}

export function Nav({ orientation = 'horizontal', className, ...props }: NavProps) {
  return (
    <nav
      className={cx('bx-nav', orientation === 'vertical' && 'bx-nav--vertical', className)}
      {...props}
    />
  )
}

export type NavItemProps = ComponentProps<'button'> & {
  active?: boolean
  /** Leading icon, e.g. `<Box />`. */
  icon?: ReactNode
}

export function NavItem({ active = false, icon, type = 'button', className, children, ...props }: NavItemProps) {
  return (
    <button
      type={type}
      aria-current={active ? 'page' : undefined}
      className={cx('bx-nav-item', className)}
      {...props}
    >
      {icon}
      {children}
    </button>
  )
}

const AVATAR_TONES: Tone[] = ['accent', 'blue', 'peach', 'green', 'rose']

/** Stable colour per name, so the same package or user always gets the same tile. */
function toneFor(name: string): Tone {
  let hash = 0
  for (const char of name) hash = (hash * 31 + char.charCodeAt(0)) | 0
  return AVATAR_TONES[Math.abs(hash) % AVATAR_TONES.length]
}

export type AvatarProps = Omit<ComponentProps<'span'>, 'children'> & {
  name: string
  /** Defaults to a colour derived from the name. */
  tone?: Tone
  size?: number
  shape?: 'rounded' | 'circle'
}

/** The first letter of a name on a coloured tile, for packages (rounded) and users (circle). */
export function Avatar({ name, tone, size = 40, shape = 'rounded', className, style, ...props }: AvatarProps) {
  return (
    <span
      role="img"
      aria-label={name}
      className={cx('bx-avatar', toneClass(tone ?? toneFor(name)), shape === 'circle' && 'bx-avatar--circle', className)}
      style={{ '--bx-avatar-size': `${size}px`, ...style } as CSSProperties}
      {...props}
    >
      {name.trim().charAt(0) || '?'}
    </span>
  )
}

export type IconCircleProps = ComponentProps<'span'> & {
  tone?: Tone
  size?: number
}

/** A glyph or number on a soft round background, e.g. a status icon or a step number. */
export function IconCircle({ tone = 'neutral', size = 28, className, style, ...props }: IconCircleProps) {
  return (
    <span
      className={cx('bx-icon-circle', toneClass(tone), className)}
      style={{ '--bx-icon-circle-size': `${size}px`, ...style } as CSSProperties}
      {...props}
    />
  )
}

export type BrandMarkProps = Omit<ComponentProps<'span'>, 'children'> & { size?: number }

export function BrandMark({ size = 30, className, style, ...props }: BrandMarkProps) {
  return (
    <span
      aria-hidden
      className={cx('bx-brand-mark', className)}
      style={{ '--bx-brand-size': `${size}px`, ...style } as CSSProperties}
      {...props}
    >
      <Sparkle />
    </span>
  )
}

/** Brand mark with a name next to it, for the top bar. */
export function Brand({ className, children, ...props }: ComponentProps<'span'>) {
  return (
    <span className={cx('bx-brand', className)} {...props}>
      <BrandMark />
      {children}
    </span>
  )
}
