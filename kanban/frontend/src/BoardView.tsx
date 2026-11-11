import { Button, cx, Textarea } from '@brxsys/ui-kit'
import { Plus } from '@brxsys/ui-kit/icons'
import { useState, type DragEvent, type KeyboardEvent } from 'react'
import type { Card, Column, Snapshot } from './api'

type Props = {
  board: Snapshot
  onMove: (card: Card, columnId: number, index: number) => void
  onOpen: (card: Card) => void
  onCreate: (columnId: number, title: string) => Promise<void>
}

/** Where a dragged card would land: a column, and the index among the column's other cards. */
type Drop = { columnId: number; index: number }

export function BoardView({ board, onMove, onOpen, onCreate }: Props) {
  const [dragged, setDragged] = useState<Card | null>(null)
  const [drop, setDrop] = useState<Drop | null>(null)

  const cardsIn = (column: Column) =>
    board.cards.filter((card) => card.column_id === column.id).sort((a, b) => a.position - b.position)

  /** The index among the column's cards (without the dragged one) above which the pointer is. */
  const dropIndex = (event: DragEvent<HTMLElement>) => {
    const items = [...event.currentTarget.querySelectorAll<HTMLElement>('[data-card]')].filter(
      (item) => Number(item.dataset.card) !== dragged?.id,
    )
    const below = items.findIndex((item) => {
      const box = item.getBoundingClientRect()
      return event.clientY < box.top + box.height / 2
    })
    return below === -1 ? items.length : below
  }

  return (
    <div className="board" role="list" aria-label="Board">
      {board.columns.map((column) => {
        const cards = cardsIn(column)
        const target = drop?.columnId === column.id ? drop.index : null
        // The indicator goes above the card at that index, among the cards that stay.
        const staying = cards.filter((card) => card.id !== dragged?.id)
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
              <span className="column-count">{cards.length}</span>
            </header>
            <ol className="column-cards" aria-label={`${column.name} cards`}>
              {cards.map((card) => (
                <li
                  key={card.id}
                  data-card={card.id}
                  className={cx(
                    'card',
                    card.id === dragged?.id && 'card--dragged',
                    card.id === above && 'card--drop-above',
                  )}
                  draggable
                  onDragStart={(event) => {
                    event.dataTransfer.effectAllowed = 'move'
                    event.dataTransfer.setData('text/plain', card.title)
                    setDragged(card)
                  }}
                  onDragEnd={() => {
                    setDragged(null)
                    setDrop(null)
                  }}
                >
                  <button type="button" className="card-open" onClick={() => onOpen(card)}>
                    <span className="card-title">{card.title}</span>
                    {card.description && <span className="card-description">{card.description}</span>}
                    <span className="card-meta">#{card.id} · {card.created_by}</span>
                  </button>
                </li>
              ))}
              {target !== null && above === undefined && <li className="drop-end" aria-hidden />}
            </ol>
            <NewCard column={column} onCreate={onCreate} />
          </section>
        )
      })}
    </div>
  )
}

function NewCard({ column, onCreate }: { column: Column; onCreate: Props['onCreate'] }) {
  const [open, setOpen] = useState(false)
  const [title, setTitle] = useState('')
  const [busy, setBusy] = useState(false)

  const submit = async () => {
    if (!title.trim() || busy) return
    setBusy(true)
    await onCreate(column.id, title.trim())
    setBusy(false)
    setTitle('')
  }

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      void submit()
    } else if (event.key === 'Escape') {
      setOpen(false)
      setTitle('')
    }
  }

  if (!open) {
    return (
      <Button variant="ghost" size="sm" icon={<Plus />} className="column-add" onClick={() => setOpen(true)}>
        Add card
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
        aria-label={`New card in ${column.name}`}
        onChange={(event) => setTitle(event.target.value)}
        onKeyDown={onKeyDown}
      />
      <div className="new-card-actions">
        <Button size="sm" variant="primary" loading={busy} disabled={!title.trim()} onClick={() => void submit()}>
          Add
        </Button>
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            setOpen(false)
            setTitle('')
          }}
        >
          Cancel
        </Button>
      </div>
    </div>
  )
}
