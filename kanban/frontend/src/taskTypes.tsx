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
import type { Tone } from '@brxsys/ui-kit'
import type { TaskType, TypeLook } from './api'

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

/** What a type icon needs: a type, or a task's look of its type. */
export type Look = { name: string; color: Tone; icon: string }

export const lookOf = (task: TypeLook): Look => ({ name: task.type_name, color: task.type_color, icon: task.type_icon })

/** A type's icon in its colour, with its name for screen readers (and as a tooltip). */
export function TypeIcon({ type, className }: { type: Look | TaskType | undefined; className?: string }) {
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
