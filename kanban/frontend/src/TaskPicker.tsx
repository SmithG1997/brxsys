import { Input } from '@brxsys/ui-kit'
import { Search } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { api, type TaskRef, type TaskType } from './api'
import { TypeIcon, typeOf } from './taskTypes'

type Props = {
  types: TaskType[]
  /** Tasks not to offer, e.g. the task itself. */
  exclude: number[]
  onPick: (task: TaskRef) => void
  onCancel: () => void
  label: string
}

/** Finds a task on any board by its number or words of its title. */
export function TaskPicker({ types, exclude, onPick, onCancel, label }: Props) {
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<TaskRef[]>([])
  const [active, setActive] = useState(0)

  useEffect(() => {
    let live = true
    const timer = setTimeout(() => {
      api.searchTasks(query).then(
        (tasks) => {
          if (!live) return
          setFound(tasks.filter((task) => !exclude.includes(task.id)))
          setActive(0)
        },
        () => live && setFound([]),
      )
    }, 150)
    return () => {
      live = false
      clearTimeout(timer)
    }
    // exclude is a fresh array on each render; its content is what matters.
  }, [query, exclude.join(',')]) // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <div className="picker">
      <Input
        autoFocus
        icon={<Search />}
        value={query}
        placeholder="Task number or title"
        aria-label={label}
        role="combobox"
        aria-expanded={found.length > 0}
        aria-controls="picker-results"
        onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown') setActive((index) => Math.min(index + 1, found.length - 1))
          else if (event.key === 'ArrowUp') setActive((index) => Math.max(index - 1, 0))
          else if (event.key === 'Enter' && found[active]) onPick(found[active])
          else if (event.key === 'Escape') {
            event.stopPropagation()
            event.preventDefault()
            onCancel()
          } else return
          event.preventDefault()
        }}
        onBlur={(event) => {
          if (!event.currentTarget.closest('.picker')?.contains(event.relatedTarget as Node)) onCancel()
        }}
      />
      {found.length > 0 && (
        <ul className="picker-results" id="picker-results" role="listbox" aria-label="Matching tasks">
          {found.map((task, index) => (
            <li key={task.id} role="option" aria-selected={index === active}>
              <button
                type="button"
                className={index === active ? 'picker-active' : undefined}
                onMouseEnter={() => setActive(index)}
                onClick={() => onPick(task)}
              >
                <TypeIcon type={typeOf(types, task.type_id)} />
                <span className="picker-title">
                  #{task.id} {task.title}
                </span>
                <span className="picker-where">
                  {task.board_name} · {task.column_name}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
