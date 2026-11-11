import { Button, cx, Textarea } from '@brxsys/ui-kit'
import { Bot, Diamond, Flag, ListTree, Lock, MessageSquare, Paperclip, Plus } from '@brxsys/ui-kit/icons'
import { useState, type DragEvent, type KeyboardEvent } from 'react'
import type { Column, TaskCard } from './api'
import { lookOf, TypeIcon } from './taskTypes'

type Props = {
  columns: Column[]
  tasks: TaskCard[]
  onMove: (task: TaskCard, columnId: number, index: number) => void
  onOpen: (task: TaskCard) => void
  onCreate: (columnId: number, title: string) => Promise<void>
  /** The column whose add form is open. */
  adding: number | null
  setAdding: (column: number | null) => void
}

/** Where a dragged task would land: a column, and the index among the column's other tasks. */
type Drop = { columnId: number; index: number }

export function BoardView({ columns, tasks, onMove, onOpen, onCreate, adding, setAdding }: Props) {
  const [dragged, setDragged] = useState<TaskCard | null>(null)
  const [drop, setDrop] = useState<Drop | null>(null)

  const tasksIn = (column: Column) =>
    tasks.filter((task) => task.column_id === column.id).sort((a, b) => a.position - b.position)

  /** The index among the column's tasks (without the dragged one) above which the pointer is. */
  const dropIndex = (event: DragEvent<HTMLElement>) => {
    const items = [...event.currentTarget.querySelectorAll<HTMLElement>('[data-task]')].filter(
      (item) => Number(item.dataset.task) !== dragged?.id,
    )
    const below = items.findIndex((item) => {
      const box = item.getBoundingClientRect()
      return event.clientY < box.top + box.height / 2
    })
    return below === -1 ? items.length : below
  }

  return (
    <div className="board" role="list" aria-label="Columns">
      {columns.map((column) => {
        const cards = tasksIn(column)
        const target = drop?.columnId === column.id ? drop.index : null
        const staying = cards.filter((task) => task.id !== dragged?.id)
        const above = target === null ? undefined : staying[target]?.id
        return (
          <section
            key={column.id}
            className={cx('column', target !== null && 'column--target')}
            role="listitem"
            aria-label={column.name}
            onDragOver={(event) => {
              if (!dragged) return
              event.preventDefault()
              event.dataTransfer.dropEffect = 'move'
              const index = dropIndex(event)
              if (drop?.columnId !== column.id || drop.index !== index) setDrop({ columnId: column.id, index })
            }}
            onDragLeave={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget as Node)) setDrop(null)
            }}
            onDrop={(event) => {
              event.preventDefault()
              if (dragged) onMove(dragged, column.id, dropIndex(event))
              setDragged(null)
              setDrop(null)
            }}
          >
            <header className="column-header">
              <h2>{column.name}</h2>
              {column.done && <span className="column-done">done</span>}
              <span className="column-count">{cards.length}</span>
            </header>
            <ol className="column-cards" aria-label={`${column.name} tasks`}>
              {cards.map((task) => (
                <li
                  key={task.id}
                  data-task={task.id}
                  className={cx(
                    'card',
                    task.waiting_on > 0 && !column.done && 'card--waiting',
                    task.id === dragged?.id && 'card--dragged',
                    task.id === above && 'card--drop-above',
                  )}
                  draggable
                  onDragStart={(event) => {
                    event.dataTransfer.effectAllowed = 'move'
                    event.dataTransfer.setData('text/plain', task.title)
                    setDragged(task)
                  }}
                  onDragEnd={() => {
                    setDragged(null)
                    setDrop(null)
                  }}
                >
                  <button type="button" className="card-open" onClick={() => onOpen(task)}>
                    {task.parent_id !== null && (
                      <span className={cx('card-parent', `bx-tone-${task.parent_type_color ?? 'neutral'}`)}>
                        <Diamond aria-hidden />
                        <span>{task.parent_title}</span>
                      </span>
                    )}
                    <span className="card-title">
                      <TypeIcon type={lookOf(task)} />
                      <span>{task.title}</span>
                    </span>
                    <span className="card-meta">
                      <span>#{task.id}</span>
                      {task.flag && (
                        <span className="card-badge card-badge--flag" title={task.flag}>
                          <Flag aria-hidden />
                          flagged
                        </span>
                      )}
                      {task.automated && (
                        <span className="card-badge card-badge--automated" title="An automation runs for it">
                          <Bot aria-hidden />
                        </span>
                      )}
                      {task.waiting_on > 0 && !column.done && (
                        <span className="card-badge card-badge--waiting" title={`Waiting on ${task.waiting_on} unfinished task(s)`}>
                          <Lock aria-hidden />
                          waits on {task.waiting_on}
                        </span>
                      )}
                      {task.subtasks > 0 && (
                        <span className="card-badge" title={`${task.subtasks_done} of ${task.subtasks} subtasks done`}>
                          <ListTree aria-hidden />
                          {task.subtasks_done}/{task.subtasks}
                        </span>
                      )}
                      {task.comments > 0 && (
                        <span className="card-badge" title={`${task.comments} comment(s)`}>
                          <MessageSquare aria-hidden />
                          {task.comments}
                        </span>
                      )}
                      {task.attachments > 0 && (
                        <span className="card-badge" title={`${task.attachments} file(s)`}>
                          <Paperclip aria-hidden />
                          {task.attachments}
                        </span>
                      )}
                    </span>
                  </button>
                </li>
              ))}
              {target !== null && above === undefined && <li className="drop-end" aria-hidden />}
            </ol>
            <NewTask column={column} onCreate={onCreate} open={adding === column.id} setOpen={(open) => setAdding(open ? column.id : null)} />
          </section>
        )
      })}
    </div>
  )
}

function NewTask({
  column,
  onCreate,
  open,
  setOpen,
}: {
  column: Column
  onCreate: Props['onCreate']
  open: boolean
  setOpen: (open: boolean) => void
}) {
  const [title, setTitle] = useState('')
  const [busy, setBusy] = useState(false)

  const submit = async () => {
    if (!title.trim() || busy) return
    setBusy(true)
    await onCreate(column.id, title.trim())
    setBusy(false)
    setTitle('')
  }
  const close = () => {
    setOpen(false)
    setTitle('')
  }
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      void submit()
    } else if (event.key === 'Escape') close()
  }

  if (!open) {
    return (
      <Button variant="ghost" size="sm" icon={<Plus />} className="column-add" onClick={() => setOpen(true)}>
        Add task
      </Button>
    )
  }
  return (
    <div className="new-card">
      <Textarea
        autoFocus
        rows={2}
        value={title}
        placeholder="What needs doing?"
        aria-label={`New task in ${column.name}`}
        onChange={(event) => setTitle(event.target.value)}
        onKeyDown={onKeyDown}
      />
      <div className="new-card-actions">
        <Button size="sm" variant="primary" loading={busy} disabled={!title.trim()} onClick={() => void submit()}>
          Add
        </Button>
        <Button size="sm" variant="ghost" onClick={close}>
          Cancel
        </Button>
      </div>
    </div>
  )
}
