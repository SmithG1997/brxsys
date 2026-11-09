import { ChevronRight } from 'lucide-react'
import { type ComponentProps, type CSSProperties, type ReactNode } from 'react'
import { cx } from '../cx'
import { toneClass, type Tone } from '../tone'

/** Centres page content at the design's width. */
export function Container({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cx('bx-container', className)} {...props} />
}

type Gap = 1 | 2 | 3 | 4 | 5 | 6

const gapStyle = (gap: Gap | undefined, style: CSSProperties | undefined) =>
  gap === undefined ? style : ({ '--bx-stack-gap': `var(--bx-space-${gap})`, ...style } as CSSProperties)

export type StackProps = ComponentProps<'div'> & {
  /** Spacing step: 1 = 4px, 2 = 8, 3 = 12, 4 = 16, 5 = 22, 6 = 28. */
  gap?: Gap
}

/** Vertical flex column. */
export function Stack({ gap, className, style, ...props }: StackProps) {
  return <div className={cx('bx-stack', className)} style={gapStyle(gap, style)} {...props} />
}

/** Horizontal flex row, vertically centred. */
export function Row({ gap, className, style, ...props }: StackProps) {
  return <div className={cx('bx-row', className)} style={gapStyle(gap, style)} {...props} />
}

export type PageHeaderProps = Omit<ComponentProps<'header'>, 'title'> & {
  title: ReactNode
  /** Line under the title. Wrap the key fact in <strong> to make it bold, as in "**6 installed.** Each runs…". */
  description?: ReactNode
  /** Above the title, e.g. `<Breadcrumbs />`. */
  breadcrumbs?: ReactNode
  /** Buttons on the right. */
  actions?: ReactNode
}

export function PageHeader({ title, description, breadcrumbs, actions, className, ...props }: PageHeaderProps) {
  return (
    <header className={cx('bx-page-header', className)} {...props}>
      <div className="bx-page-header-text">
        {breadcrumbs}
        <h1 className="bx-h1">{title}</h1>
        {description && <p className="bx-lead">{description}</p>}
      </div>
      {actions && <div className="bx-page-header-actions">{actions}</div>}
    </header>
  )
}

export type Crumb = { label: ReactNode; href?: string; onClick?: () => void }

/** The last crumb is the current page. */
export function Breadcrumbs({ items, className }: { items: Crumb[]; className?: string }) {
  return (
    <nav aria-label="Breadcrumb">
      <ol className={cx('bx-breadcrumbs', className)}>
        {items.map((item, index) => (
          <li key={index}>
            {index > 0 && <ChevronRight aria-hidden />}
            {index === items.length - 1 ? (
              <span aria-current="page">{item.label}</span>
            ) : (
              <a
                href={item.href ?? '#'}
                onClick={
                  item.onClick &&
                  ((event) => {
                    event.preventDefault()
                    item.onClick?.()
                  })
                }
              >
                {item.label}
              </a>
            )}
          </li>
        ))}
      </ol>
    </nav>
  )
}

export type CardProps = ComponentProps<'section'> & {
  /** `flat` for less important groups, `dashed` for placeholders and calls to action. */
  variant?: 'default' | 'flat' | 'dashed'
  /** Lifts on hover; use when the whole card is clickable. */
  interactive?: boolean
}

export function Card({ variant = 'default', interactive = false, className, ...props }: CardProps) {
  return (
    <section
      className={cx(
        'bx-card',
        variant !== 'default' && `bx-card--${variant}`,
        interactive && 'bx-card--interactive',
        className,
      )}
      {...props}
    />
  )
}

export type CardHeaderProps = Omit<ComponentProps<'div'>, 'title'> & {
  title: ReactNode
  description?: ReactNode
  /** Short muted note on the same line as the title, e.g. "Same permissions for everyone". */
  aside?: ReactNode
  /** Leading element before the title, e.g. a step number. */
  icon?: ReactNode
  actions?: ReactNode
}

export function CardHeader({ title, description, aside, icon, actions, className, ...props }: CardHeaderProps) {
  return (
    <div className={cx('bx-card-header', className)} {...props}>
      <div className="bx-card-header-text">
        <h2 className="bx-card-title">
          {icon}
          {title}
          {aside && <span className="bx-card-description">{aside}</span>}
        </h2>
        {description && <p className="bx-card-description">{description}</p>}
      </div>
      {actions}
    </div>
  )
}

/** A recessed box inside a card. */
export function Inset({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cx('bx-inset', className)} {...props} />
}

export type StatProps = Omit<ComponentProps<'div'>, 'children'> & {
  label: ReactNode
  value: ReactNode
  detail?: ReactNode
  /** Colours the value, e.g. green for "OK". */
  tone?: Tone
  children?: ReactNode
}

/** A labelled number, e.g. "Restarts / 0 / in the last 24 h". Children render below (e.g. a Meter). */
export function Stat({ label, value, detail, tone, className, children, ...props }: StatProps) {
  return (
    <div className={cx('bx-stat', tone && toneClass(tone), className)} {...props}>
      <span className="bx-stat-label">{label}</span>
      <span className="bx-stat-value">{value}</span>
      {detail && <span className="bx-stat-detail">{detail}</span>}
      {children}
    </div>
  )
}

export type MeterProps = Omit<ComponentProps<'div'>, 'children'> & {
  /** 0 to 1. */
  value: number
  tone?: Tone
  label?: string
}

export function Meter({ value, tone = 'accent', label, className, ...props }: MeterProps) {
  const clamped = Math.min(1, Math.max(0, value))
  return (
    <div
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(clamped * 100)}
      className={cx('bx-meter', toneClass(tone), className)}
      {...props}
    >
      <div className="bx-meter-fill" style={{ width: `${clamped * 100}%` }} />
    </div>
  )
}
