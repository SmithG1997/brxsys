import { Check, Clock } from 'lucide-react'
import type { ComponentProps, ReactNode } from 'react'
import { cx } from '../cx'
import { IconCircle } from './Badges'

/** Rows separated by hairlines. */
export function List({ className, ...props }: ComponentProps<'ul'>) {
  return <ul className={cx('bx-list', className)} {...props} />
}

export type ListItemProps = Omit<ComponentProps<'li'>, 'title'> & {
  /** Leading element: an Avatar or IconCircle. */
  leading?: ReactNode
  title: ReactNode
  description?: ReactNode
  /** Muted text before the actions, e.g. "used 12 min ago". */
  meta?: ReactNode
  actions?: ReactNode
  /** Greys out the text, e.g. a replaced version. */
  muted?: boolean
}

export function ListItem({
  leading,
  title,
  description,
  meta,
  actions,
  muted = false,
  className,
  ...props
}: ListItemProps) {
  return (
    <li className={cx('bx-list-item', muted && 'bx-list-item--muted', className)} {...props}>
      {leading}
      <div className="bx-list-item-text">
        <div className="bx-list-item-title">{title}</div>
        {description && <div className="bx-list-item-description">{description}</div>}
      </div>
      {meta && <span className="bx-list-item-meta">{meta}</span>}
      {actions && <div className="bx-list-item-actions">{actions}</div>}
    </li>
  )
}

export type DescriptionItem = {
  label: ReactNode
  value: ReactNode
  /** Monospace value, for routes, addresses and event names. */
  mono?: boolean
}

/** Label / value rows, e.g. a manifest summary or connection details. */
export function DescriptionList({ items, className }: { items: DescriptionItem[]; className?: string }) {
  return (
    <dl className={cx('bx-dl', className)}>
      {items.map((item, index) => (
        <div className="bx-dl-row" key={index}>
          <dt>{item.label}</dt>
          <dd className={item.mono ? 'bx-mono' : undefined}>{item.value}</dd>
        </div>
      ))}
    </dl>
  )
}

export type TableProps = ComponentProps<'table'> & {
  /** Class of the wrapper <div> that scrolls sideways on narrow screens; `className` goes on the <table>. */
  wrapperClassName?: string
}

/**
 * A styled <table> in a wrapper that scrolls sideways when the table doesn't fit, so it never widens the page.
 * Use `bx-table-strong` on a cell for the primary column, `bx-table-end` to right-align.
 */
export function Table({ className, wrapperClassName, ...props }: TableProps) {
  return (
    <div className={cx('bx-table-wrap', wrapperClassName)}>
      <table className={cx('bx-table', className)} {...props} />
    </div>
  )
}

export type StepStatus = 'done' | 'active' | 'pending'

export type Step = {
  title: ReactNode
  description?: ReactNode
  /** Omit to show the step number instead of a status. */
  status?: StepStatus
}

function StepMarker({ index, status }: { index: number; status?: StepStatus }) {
  switch (status) {
    case 'done':
      return (
        <IconCircle tone="green">
          <Check />
        </IconCircle>
      )
    case 'active':
      return (
        <IconCircle tone="blue">
          <span className="bx-step-dot" />
        </IconCircle>
      )
    case 'pending':
      return (
        <IconCircle>
          <Clock />
        </IconCircle>
      )
    default:
      return <IconCircle tone="accent">{index + 1}</IconCircle>
  }
}

/** A numbered plan or a progress list ("Unpack the zip ✓, Start the container …"). */
export function Steps({ items, className }: { items: Step[]; className?: string }) {
  return (
    <ol className={cx('bx-steps', className)}>
      {items.map((step, index) => (
        <li
          key={index}
          className={cx('bx-step', step.status && `bx-step--${step.status}`)}
          aria-current={step.status === 'active' ? 'step' : undefined}
        >
          <StepMarker index={index} status={step.status} />
          <div className="bx-step-text">
            <span className="bx-step-title">{step.title}</span>
            {step.description && <span className="bx-step-description">{step.description}</span>}
          </div>
        </li>
      ))}
    </ol>
  )
}
