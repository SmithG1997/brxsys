import { cx } from '@brxsys/ui-kit'
import {
  BookOpen,
  Bug,
  Diamond,
  FileText,
  Flag,
  Layers,
  SquareCheck,
  Star,
  Wrench,
  Zap,
  type LucideIcon,
} from '@brxsys/ui-kit/icons'
import type { TaskType } from './api'

/** The icons a type can have; the backend accepts the same names. */
export const TYPE_ICONS: Record<string, LucideIcon> = {
  diamond: Diamond,
  book: BookOpen,
  check: SquareCheck,
  bug: Bug,
  wrench: Wrench,
  flag: Flag,
  star: Star,
  zap: Zap,
  layers: Layers,
  file: FileText,
}

/** A type's icon in its colour, with its name for screen readers (and as a tooltip). */
export function TypeIcon({ type, className }: { type: TaskType | undefined; className?: string }) {
  const Icon = TYPE_ICONS[type?.icon ?? 'check'] ?? SquareCheck
  return (
    <span
      className={cx('type-icon', `bx-tone-${type?.color ?? 'neutral'}`, className)}
      title={type?.name}
      role="img"
      aria-label={type?.name ?? 'Task'}
    >
      <Icon aria-hidden />
    </span>
  )
}

export const typeOf = (types: TaskType[], id: number | null | undefined) =>
  types.find((type) => type.id === id)
