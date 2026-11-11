import { Button, Field, formatTimeAgo, Input, Modal, Select, Textarea } from '@brxsys/ui-kit'
import { SquareKanban, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import type { Card, Column } from './api'

type Props = {
  /** The open card; none when closed. */
  card: Card | null
  columns: Column[]
  onClose: () => void
  onSave: (changes: { title: string; description: string }) => Promise<void>
  onMove: (columnId: number) => void
  onDelete: () => Promise<void>
}

/** A card's details: edit its title and description, move it to another stage, or delete it. */
export function CardDialog({ card, columns, onClose, onSave, onMove, onDelete }: Props) {
  const [title, setTitle] = useState('')
  const [description, setDescription] = useState('')
  const [busy, setBusy] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)

  // Fresh fields for each card opened.
  const cardId = card?.id
  useEffect(() => {
    setTitle(card?.title ?? '')
    setDescription(card?.description ?? '')
    setConfirmDelete(false)
    // Only when another card opens, not when this one changes under the form.
  }, [cardId]) // eslint-disable-line react-hooks/exhaustive-deps

  const run = async (action: () => Promise<void>) => {
    setBusy(true)
    await action()
    setBusy(false)
  }

  return (
    <Modal
      open={card !== null}
      onClose={onClose}
      title={card ? `Card #${card.id}` : ''}
      description={card && `Added by ${card.created_by} ${formatTimeAgo(card.created_at)}`}
      icon={confirmDelete ? <Trash2 /> : <SquareKanban />}
      tone={confirmDelete ? 'rose' : 'accent'}
      actions={
        confirmDelete ? (
          <>
            <Button variant="ghost" onClick={() => setConfirmDelete(false)}>
              Keep it
            </Button>
            <Button variant="danger" loading={busy} onClick={() => void run(onDelete)}>
              Delete card
            </Button>
          </>
        ) : (
          <>
            <Button variant="soft-danger" icon={<Trash2 />} onClick={() => setConfirmDelete(true)}>
              Delete
            </Button>
            <span className="modal-spacer" />
            <Button variant="ghost" onClick={onClose}>
              Cancel
            </Button>
            <Button
              variant="primary"
              loading={busy}
              disabled={!title.trim()}
              onClick={() => void run(() => onSave({ title, description }))}
            >
              Save
            </Button>
          </>
        )
      }
    >
      {card && (
        <div className="card-form">
          {confirmDelete && <p>“{card.title}” and its details will be gone. Its history stays in the activity.</p>}
          <Field label="Title">
            <Input value={title} onChange={(event) => setTitle(event.target.value)} maxLength={200} />
          </Field>
          <Field label="Description">
            <Textarea rows={6} value={description} onChange={(event) => setDescription(event.target.value)} />
          </Field>
          <Field label="Stage" hint="Moves it to the bottom of that stage right away.">
            <Select value={card.column_id} onChange={(event) => onMove(Number(event.target.value))}>
              {columns.map((column) => (
                <option key={column.id} value={column.id}>
                  {column.name}
                </option>
              ))}
            </Select>
          </Field>
        </div>
      )}
    </Modal>
  )
}
