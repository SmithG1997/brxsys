import { Button, Checkbox, cx, Field, IconButton, Input, Modal, Select, Textarea, useToast, type Tone } from '@brxsys/ui-kit'
import { ArrowDown, ArrowUp, Plus, Settings, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { api, type Board, type Column, type Folder } from './api'

export const TONES: Tone[] = ['accent', 'blue', 'green', 'peach', 'rose', 'neutral']

type Props = {
  open: boolean
  board: Board
  columns: Column[]
  folders: Folder[]
  onClose: () => void
  /** After a change, to reload the board and the tree. */
  onChanged: () => void
  onDeleted: () => void
}

/** A board's name, description, colour, folder and columns; and deleting it. */
export function BoardSettings({ open, board, columns, folders, onClose, onChanged, onDeleted }: Props) {
  const toast = useToast()
  const [name, setName] = useState(board.name)
  const [description, setDescription] = useState(board.description)
  const [newColumn, setNewColumn] = useState('')
  const [confirmDelete, setConfirmDelete] = useState(false)

  useEffect(() => {
    if (!open) return
    setName(board.name)
    setDescription(board.description)
    setConfirmDelete(false)
  }, [open, board.id]) // eslint-disable-line react-hooks/exhaustive-deps

  const run = async (change: () => Promise<unknown>) => {
    try {
      await change()
      onChanged()
      return true
    } catch (err) {
      toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })
      return false
    }
  }

  const saveDetails = () => {
    const changes: { name?: string; description?: string } = {}
    if (name.trim() && name.trim() !== board.name) changes.name = name.trim()
    if (description !== board.description) changes.description = description
    if (Object.keys(changes).length) void run(() => api.updateBoard(board.id, changes))
  }

  return (
    <Modal
      open={open}
      onClose={onClose}
      className="settings-modal"
      icon={<Settings />}
      title="Board settings"
      description={board.name}
      actions={
        <div className="task-actions">
          {confirmDelete ? (
            <>
              <span className="task-delete-note">Delete “{board.name}” with all its tasks, comments and files?</span>
              <Button variant="ghost" onClick={() => setConfirmDelete(false)}>
                Keep it
              </Button>
              <Button variant="danger" onClick={() => void run(() => api.deleteBoard(board.id)).then((ok) => ok && onDeleted())}>
                Delete board
              </Button>
            </>
          ) : (
            <>
              <Button variant="soft-danger" icon={<Trash2 />} onClick={() => setConfirmDelete(true)}>
                Delete board
              </Button>
              <span className="spacer" />
              <Button variant="primary" onClick={onClose}>
                Done
              </Button>
            </>
          )}
        </div>
      }
    >
      <div className="settings-form">
        <Field label="Name">
          <Input value={name} maxLength={100} onChange={(event) => setName(event.target.value)} onBlur={saveDetails} />
        </Field>
        <Field label="Description" hint="What the board is for and what a task on it means.">
          <Textarea rows={3} value={description} onChange={(event) => setDescription(event.target.value)} onBlur={saveDetails} />
        </Field>
        <div className="settings-row">
          <Field label="Colour">
            <div className="swatches" role="radiogroup" aria-label="Colour">
              {TONES.map((tone) => (
                <button
                  key={tone}
                  type="button"
                  role="radio"
                  aria-checked={board.color === tone}
                  aria-label={tone}
                  className={cx('swatch', `bx-tone-${tone}`, board.color === tone && 'swatch--on')}
                  onClick={() => void run(() => api.updateBoard(board.id, { color: tone }))}
                />
              ))}
            </div>
          </Field>
          <Field label="Folder">
            <Select
              value={board.folder_id ?? ''}
              onChange={(event) =>
                void run(() => api.updateBoard(board.id, { folder_id: event.target.value ? Number(event.target.value) : null }))
              }
            >
              <option value="">No folder (top)</option>
              {folderOptions(folders).map(([folder, depth]) => (
                <option key={folder.id} value={folder.id}>
                  {'\u2003'.repeat(depth)}
                  {folder.name}
                </option>
              ))}
            </Select>
          </Field>
        </div>

        <Field label="Columns" hint="In order. Tasks in a done column are finished: what waits on them can go on.">
          <ol className="column-list">
            {columns.map((column, index) => (
              <li key={column.id}>
                <ColumnName column={column} onRename={(next) => void run(() => api.updateColumn(column.id, { name: next }))} />
                <Checkbox
                  label="Done"
                  checked={column.done}
                  onChange={(event) => void run(() => api.updateColumn(column.id, { done: event.target.checked }))}
                />
                <IconButton size="sm" variant="ghost" label={`Move ${column.name} up`} icon={<ArrowUp />} disabled={index === 0} onClick={() => void run(() => api.moveColumn(column.id, index - 1))} />
                <IconButton
                  size="sm"
                  variant="ghost"
                  label={`Move ${column.name} down`}
                  icon={<ArrowDown />}
                  disabled={index === columns.length - 1}
                  onClick={() => void run(() => api.moveColumn(column.id, index + 1))}
                />
                <IconButton size="sm" variant="ghost" label={`Delete ${column.name}`} icon={<Trash2 />} disabled={columns.length === 1} onClick={() => void run(() => api.deleteColumn(column.id))} />
              </li>
            ))}
          </ol>
          <form
            className="inline-form"
            onSubmit={(event) => {
              event.preventDefault()
              if (newColumn.trim()) void run(() => api.addColumn(board.id, newColumn.trim())).then((ok) => ok && setNewColumn(''))
            }}
          >
            <input className="inline-input" value={newColumn} maxLength={100} placeholder="New column" aria-label="New column" onChange={(event) => setNewColumn(event.target.value)} />
            <Button size="sm" type="submit" icon={<Plus />} disabled={!newColumn.trim()}>
              Add column
            </Button>
          </form>
        </Field>
      </div>
    </Modal>
  )
}

/** A column's name, saved when the field is left. */
function ColumnName({ column, onRename }: { column: Column; onRename: (name: string) => void }) {
  const [value, setValue] = useState(column.name)
  useEffect(() => setValue(column.name), [column.name])
  return (
    <input
      className="inline-input"
      value={value}
      maxLength={100}
      aria-label={`Name of ${column.name}`}
      onChange={(event) => setValue(event.target.value)}
      onBlur={() => {
        if (value.trim() && value.trim() !== column.name) onRename(value.trim())
        else setValue(column.name)
      }}
      onKeyDown={(event) => event.key === 'Enter' && event.currentTarget.blur()}
    />
  )
}

/** Folders in tree order, with their depth. */
export function folderOptions(folders: Folder[]): [Folder, number][] {
  const out: [Folder, number][] = []
  const visit = (parent: number | null, depth: number) => {
    for (const folder of folders.filter((f) => f.parent_id === parent)) {
      out.push([folder, depth])
      visit(folder.id, depth + 1)
    }
  }
  visit(null, 0)
  return out
}
