import { Button, cx, IconButton, Modal, Textarea } from '@brxsys/ui-kit'
import { ArrowRightLeft, Bot, Check, Diamond, Ellipsis, Flag, ListTree, Lock, MessageSquare, Paperclip, Plus } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type DragEvent, type KeyboardEvent } from 'react'
import type { Column, TaskCard } from './api'
import { lookOf, TypeIcon } from './taskTypes'

type Props = {
  /** The board's id, under which its scroll position is kept while a task is open. */
  boardId: number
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

/** The end of a column, for moves that don't pick a place in it. */
const END = Number.MAX_SAFE_INTEGER

/** Where a board was scrolled to: the column at its left edge, and each column's own scroll. */
type Position = { left: number; column: number | null; tops: Map<number, number> }

/**
 * Board positions, kept while this page lives: opening a task replaces the board, and Back
 * would land on the first column again (on phones, every task opened sends you to column 1).
 */
const positions = new Map<number, Position>()

export function BoardView({ boardId, columns, tasks, onMove, onOpen, onCreate, adding, setAdding }: Props) {
  const [dragged, setDragged] = useState<TaskCard | null>(null)
  const [drop, setDrop] = useState<Drop | null>(null)
  /** The task a column is being picked for, without dragging it (touch screens). */
  const [movingId, setMovingId] = useState<number | null>(null)
  const moving = tasks.find((task) => task.id === movingId) ?? null
  /** When the picker opened: the second tap of a double tap on "⋯" lands on its backdrop. */
  const movingSince = useRef(0)
  const startMoving = (id: number) => {
    movingSince.current = performance.now()
    setMovingId(id)
  }
  /** The column at the board's left edge: on phones, the one on screen, marked in the tabs. */
  const [current, setCurrent] = useState(0)
  const boardRef = useRef<HTMLDivElement>(null)
  const tabsRef = useRef<HTMLElement>(null)

  const columnElements = () => [...(boardRef.current?.querySelectorAll<HTMLElement>(':scope > .column') ?? [])]

  const findCurrent = useCallback(() => {
    const board = boardRef.current
    if (!board) return
    const left = board.getBoundingClientRect().left
    let best = 0
    let distance = Infinity
    columnElements().forEach((column, index) => {
      const d = Math.abs(column.getBoundingClientRect().left - left)
      if (d < distance) {
        distance = d
        best = index
      }
    })
    setCurrent(best)
  }, [])

  // Back on the board from a task: where it was, before the first paint. On phones, where the
  // columns snap, by column (the frame may have changed width since); elsewhere by pixels.
  useLayoutEffect(() => {
    const board = boardRef.current
    const saved = positions.get(boardId)
    if (!board || !saved) return
    const elements = columnElements()
    const column = elements.find((element) => Number(element.dataset.column) === saved.column)
    if (column && getComputedStyle(board).scrollSnapType !== 'none') {
      board.scrollLeft += column.getBoundingClientRect().left - board.getBoundingClientRect().left
    } else {
      board.scrollLeft = saved.left
    }
    for (const element of elements) {
      const top = saved.tops.get(Number(element.dataset.column))
      if (!top) continue
      element.scrollTop = top
      const cards = element.querySelector<HTMLElement>('.column-cards')
      if (cards) cards.scrollTop = top
    }
    // Only when the board mounts: later changes to the tasks keep the scroll as it is.
  }, [boardId]) // eslint-disable-line react-hooks/exhaustive-deps

  // Remembers the position on every scroll, the board's and its columns' (scroll doesn't bubble,
  // but it can be caught on the way down).
  useEffect(() => {
    const board = boardRef.current
    if (!board) return
    const save = () => {
      const left = board.getBoundingClientRect().left
      const tops = new Map<number, number>()
      let column: number | null = null
      let distance = Infinity
      for (const element of columnElements()) {
        const id = Number(element.dataset.column)
        // A column scrolls as a whole in short frames, its cards on their own otherwise.
        const top = element.scrollTop || (element.querySelector<HTMLElement>('.column-cards')?.scrollTop ?? 0)
        if (top) tops.set(id, top)
        const d = Math.abs(element.getBoundingClientRect().left - left)
        if (d < distance) {
          distance = d
          column = id
        }
      }
      positions.set(boardId, { left: board.scrollLeft, column, tops })
    }
    board.addEventListener('scroll', save, { capture: true, passive: true })
    return () => board.removeEventListener('scroll', save, { capture: true })
  }, [boardId]) // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    findCurrent()
    window.addEventListener('resize', findCurrent)
    return () => window.removeEventListener('resize', findCurrent)
  }, [findCurrent, columns.length])

  /** Scrolls the board sideways so a column starts at its left edge. */
  const showColumn = (index: number) => {
    const board = boardRef.current
    const column = columnElements()[index]
    if (!board || !column) return
    const offset = column.getBoundingClientRect().left - board.getBoundingClientRect().left
    board.scrollTo({ left: board.scrollLeft + offset, behavior: 'smooth' })
  }

  // The tab of the column on screen stays in view in the tabs' own scroller.
  useEffect(() => {
    const tabs = tabsRef.current
    const tab = tabs?.children[current] as HTMLElement | undefined
    if (!tabs || !tab) return
    const box = tabs.getBoundingClientRect()
    const own = tab.getBoundingClientRect()
    // Whole pixels: WebKit truncates a fractional scrollLeft, which would leave the tab clipped.
    if (own.left < box.left) tabs.scrollLeft -= Math.ceil(box.left - own.left)
    else if (own.right > box.right) tabs.scrollLeft += Math.ceil(own.right - box.right)
  }, [current, columns.length])

  // A column whose add form opens (e.g. from the header's "New task") comes into view. Its
  // element is found by id, so this runs when the form opens, not each time the columns change.
  useEffect(() => {
    const board = boardRef.current
    const column = adding === null ? null : board?.querySelector<HTMLElement>(`:scope > [data-column="${adding}"]`)
    if (!board || !column) return
    const box = board.getBoundingClientRect()
    const own = column.getBoundingClientRect()
    if (own.left < box.left - 1 || own.right > box.right + 1) {
      board.scrollTo({ left: board.scrollLeft + own.left - box.left })
    }
  }, [adding])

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
    <div className="board-area">
      {/* On phones, where one column fills the screen: which one it is, and a tap away from the others. */}
      <nav className="column-tabs" ref={tabsRef} aria-label="Go to column">
        {columns.map((column, index) => (
          <button
            key={column.id}
            type="button"
            className={cx('column-tab', index === current && 'column-tab--on')}
            aria-current={index === current}
            onClick={() => showColumn(index)}
          >
            <span className="column-tab-name">{column.name}</span>
            <span className="column-tab-count">{tasks.filter((task) => task.column_id === column.id).length}</span>
          </button>
        ))}
      </nav>
      <div className="board" role="list" aria-label="Columns" ref={boardRef} onScroll={findCurrent}>
        {columns.map((column) => {
          const cards = tasksIn(column)
          const target = drop?.columnId === column.id ? drop.index : null
          const staying = cards.filter((task) => task.id !== dragged?.id)
          const above = target === null ? undefined : staying[target]?.id
          return (
            <section
              key={column.id}
              data-column={column.id}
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
                    {/* Dragging needs a mouse: on touch screens this moves the task instead. */}
                    <IconButton
                      variant="ghost"
                      size="sm"
                      className="card-more"
                      label={`Move #${task.id} to column…`}
                      icon={<Ellipsis />}
                      onClick={() => startMoving(task.id)}
                    />
                  </li>
                ))}
                {target !== null && above === undefined && <li className="drop-end" aria-hidden />}
              </ol>
              <NewTask column={column} onCreate={onCreate} open={adding === column.id} setOpen={(open) => setAdding(open ? column.id : null)} />
            </section>
          )
        })}
      </div>
      <Modal
        open={moving !== null}
        onClose={() => performance.now() - movingSince.current > 400 && setMovingId(null)}
        className="card-move"
        icon={<ArrowRightLeft />}
        title="Move to column…"
        description={moving ? `#${moving.id} ${moving.title}` : undefined}
        actions={<Button onClick={() => setMovingId(null)}>Cancel</Button>}
      >
        {moving && (
          <ul className="tree-menu-list" aria-label="Columns">
            {columns.map((column) => {
              const here = column.id === moving.column_id
              return (
                <li key={column.id}>
                  <button
                    type="button"
                    className="tree-menu-option"
                    disabled={here}
                    aria-current={here}
                    onClick={() => {
                      setMovingId(null)
                      onMove(moving, column.id, END)
                    }}
                  >
                    <span className="tree-menu-label">{column.name}</span>
                    {column.done && <span className="column-done">done</span>}
                    {here && <Check aria-label="Here now" />}
                  </button>
                </li>
              )
            })}
          </ul>
        )}
      </Modal>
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
  const form = useRef<HTMLDivElement>(null)

  // The form stays in view when it opens and when the frame gets shorter (the on-screen keyboard
  // opening, a rotation): in short frames its column scrolls as a whole to show it (index.css).
  useEffect(() => {
    if (!open) return
    const show = () => form.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    show()
    const onResize = () => {
      if (form.current?.contains(document.activeElement)) show()
    }
    window.addEventListener('resize', onResize)
    window.visualViewport?.addEventListener('resize', onResize)
    return () => {
      window.removeEventListener('resize', onResize)
      window.visualViewport?.removeEventListener('resize', onResize)
    }
  }, [open])

  const submit = async () => {
    if (!title.trim() || busy) return
    setBusy(true)
    await onCreate(column.id, title.trim())
    setBusy(false)
    setTitle('')
    // The new task is at the end of the column: show it above the form, which stays open.
    requestAnimationFrame(() => {
      const cards = form.current?.closest('.column')?.querySelector('.column-cards')
      cards?.scrollTo({ top: cards.scrollHeight })
      form.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    })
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
    <div className="new-card" ref={form}>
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
