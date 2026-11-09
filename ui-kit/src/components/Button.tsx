import type { ComponentProps, ReactNode } from 'react'
import { cx } from '../cx'

export type ButtonVariant = 'default' | 'primary' | 'soft' | 'ghost' | 'danger' | 'soft-danger' | 'success'

export type ButtonProps = ComponentProps<'button'> & {
  variant?: ButtonVariant
  size?: 'md' | 'sm'
  /** Leading icon, e.g. `<Plus />`. */
  icon?: ReactNode
  /** Shows a spinner in place of the icon and disables the button. */
  loading?: boolean
  /** Stretches the button to the full width of its container. */
  block?: boolean
}

export function Button({
  variant = 'default',
  size = 'md',
  icon,
  loading = false,
  block = false,
  disabled,
  type = 'button',
  className,
  children,
  ...props
}: ButtonProps) {
  return (
    <button
      type={type}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      className={cx(
        'bx-button',
        variant !== 'default' && `bx-button--${variant}`,
        size === 'sm' && 'bx-button--sm',
        block && 'bx-button--block',
        className,
      )}
      {...props}
    >
      {loading ? <span className="bx-spinner" aria-hidden /> : icon}
      {children}
    </button>
  )
}

export type IconButtonProps = Omit<ComponentProps<'button'>, 'children'> & {
  /** Accessible name; also shown as the tooltip. */
  label: string
  icon: ReactNode
  variant?: 'default' | 'ghost' | 'primary' | 'danger'
  size?: 'md' | 'sm'
}

export function IconButton({
  label,
  icon,
  variant = 'default',
  size = 'md',
  type = 'button',
  className,
  ...props
}: IconButtonProps) {
  return (
    <button
      type={type}
      aria-label={label}
      title={label}
      className={cx(
        'bx-icon-button',
        variant !== 'default' && `bx-icon-button--${variant}`,
        size === 'sm' && 'bx-icon-button--sm',
        className,
      )}
      {...props}
    >
      {icon}
    </button>
  )
}

/** A text-only action, e.g. "Replace" or "All versions". */
export function LinkButton({ type = 'button', className, ...props }: ComponentProps<'button'>) {
  return <button type={type} className={cx('bx-link-button', className)} {...props} />
}
