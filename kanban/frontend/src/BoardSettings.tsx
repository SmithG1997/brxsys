import { Button, Checkbox, cx, Field, IconButton, Input, Modal, Select, Textarea, useToast, type Tone } from '@brxsys/ui-kit'
import { ArrowDown, ArrowUp, Columns3, Plus, Settings, Shapes, SlidersHorizontal, Trash2, type LucideIcon } from '@brxsys/ui-kit/icons'
import { useEffect, useState, type ReactNode } from 'react'
import { api, type Board, type Column, type Folder, type TaskType } from './api'
import { TypeIcon, TYPE_ICONS } from './taskTypes'

export const TONES: Tone[] = ['accent', 'blue', 'green', 'peach', 'rose', 'neutral']

/** The pages of the board's settings, in the menu's order. More come with automations. */
export const SECTIONS = [
  { id: 'general', label: 'General', icon: SlidersHorizontal },
  { id: 'columns', label: 'Columns', icon: Columns3 },
  { id: 'types', label: 'Task types', icon: Shapes },
] as const satisfies readonly { id: string; label: string; icon: LucideIcon }[]

export type Section = (typeof SECTIONS)[number]['id']

type Props = {
  open: boolean
  section: Section
  onSection: (section: Section) => void
  board: Board
  columns: Column[]
  types: TaskType[]
  folders: Folder[]
  onClose: () => void
  /** After a change, to reload the board and the tree. */
  onChanged: () => void
  onDeleted: () => void
}

/** A board's settings: a menu of pages on the left, the chosen page on the right. */
export function BoardSettings({ open, section, onSection, board, columns, types, folders, onClose, onChanged, onDeleted }: Props) {
  const toast = useToast()

  /** Runs a change and reloads; errors become toasts. */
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

  return (
    <Modal
      open={open}
      onClose={onClose}
      className="settings-modal"
      icon={<Settings />}
      title="Board settings"
      description={board.name}
      actions={
        <Button variant="primary" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="settings-split">
        <nav className="settings-nav" aria-label="Settings pages">
          {SECTIONS.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              className={cx('settings-nav-item', section === id && 'settings-nav-item--on')}
              aria-current={section === id ? 'page' : undefined}
              onClick={() => onSection(id)}
            >
              <Icon aria-hidden />
              {label}
            </button>
          ))}
        </nav>
        <div className="settings-page">
          {section === 'general' && <General board={board} folders={folders} run={run} onDeleted={onDeleted} open={open} />}
          {section === 'columns' && <Columns board={board} columns={columns} run={run} />}
          {section === 'types' && <Types board={board} types={types} run={run} />}
        </div>
      </div>
    </Modal>
  )
}

type Run = (change: () => Promise<unknown>) => Promise<boolean>

export function Page({ title, description, children }: { title: string; description: string; children: ReactNode }) {
  return (
    <section className="settings-section" aria-label={title}>
      <header>
        <h3>{title}</h3>
        <p>{description}</p>
      </header>
      {children}
    </section>
  )
}

function General({ board, folders, run, onDeleted, open }: { board: Board; folders: Folder[]; run: Run; onDeleted: () => void; open: boolean }) {
  const [name, setName] = useState(board.name)
  const [description, setDescription] = useState(board.description)
  const [confirmDelete, setConfirmDelete] = useState(false)

  useEffect(() => {
    setName(board.name)
    setDescription(board.description)
    setConfirmDelete(false)
  }, [open, board.id]) // eslint-disable-line react-hooks/exhaustive-deps

  const save = () => {
    const changes: { name?: string; description?: string } = {}
    if (name.trim() && name.trim() !== board.name) changes.name = name.trim()
    if (description !== board.description) changes.description = description
    if (Object.keys(changes).length) void run(() => api.updateBoard(board.id, changes))
  }

  return (
    <Page title="General" description="What the board is called, what it's for, and where it is.">
      <div className="settings-form">
        <Field label="Name">
          <Input value={name} maxLength={100} onChange={(event) => setName(event.target.value)} onBlur={save} />
        </Field>
        <Field label="Description" hint="What the board is for and what a task on it means.">
          <Textarea rows={3} value={description} onChange={(event) => setDescription(event.target.value)} onBlur={save} />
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

        <div className="danger-zone">
          <div>
            <strong>Delete the board</strong>
            <p>Its columns, task types, tasks, comments and files go with it. Subtasks on other boards stay.</p>
          </div>
          {confirmDelete ? (
            <div className="danger-actions">
              <Button variant="ghost" onClick={() => setConfirmDelete(false)}>
                Keep it
              </Button>
              <Button variant="danger" onClick={() => void run(() => api.deleteBoard(board.id)).then((ok) => ok && onDeleted())}>
                Delete “{board.name}”
              </Button>
            </div>
          ) : (
            <Button variant="soft-danger" icon={<Trash2 />} onClick={() => setConfirmDelete(true)}>
              Delete board
            </Button>
          )}
        </div>
      </div>
    </Page>
  )
}

function Columns({ board, columns, run }: { board: Board; columns: Column[]; run: Run }) {
  const [name, setName] = useState('')
  return (
    <Page title="Columns" description="The stages a task goes through, in order. Tasks in a done column are finished: what waits on them can go on.">
      <ol className="column-list">
        {columns.map((column, index) => (
          <li key={column.id}>
            <NameField value={column.name} max={100} label={`Name of ${column.name}`} onSave={(next) => void run(() => api.updateColumn(column.id, { name: next }))} />
            <Checkbox label="Done" checked={column.done} onChange={(event) => void run(() => api.updateColumn(column.id, { done: event.target.checked }))} />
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
      <AddForm
        value={name}
        onChange={setName}
        placeholder="New column"
        button="Add column"
        max={100}
        onAdd={() => run(() => api.addColumn(board.id, name.trim())).then((ok) => ok && setName(''))}
      />
    </Page>
  )
}

function Types({ board, types, run }: { board: Board; types: TaskType[]; run: Run }) {
  const [name, setName] = useState('')
  return (
    <Page title="Task types" description="The kinds of task on this board, e.g. epics for a feature plan and its subtasks. A type in use can't be deleted.">
      <ol className="type-list">
        {types.map((type) => (
          <li key={type.id}>
            <TypeIcon type={type} />
            <NameField value={type.name} max={40} label={`Name of ${type.name}`} onSave={(next) => void run(() => api.updateType(type.id, { name: next }))} />
            <Select value={type.color} aria-label={`Colour of ${type.name}`} onChange={(event) => void run(() => api.updateType(type.id, { color: event.target.value as Tone }))}>
              {TONES.map((tone) => (
                <option key={tone} value={tone}>
                  {tone}
                </option>
              ))}
            </Select>
            <Select value={type.icon} aria-label={`Icon of ${type.name}`} onChange={(event) => void run(() => api.updateType(type.id, { icon: event.target.value }))}>
              {Object.keys(TYPE_ICONS).map((icon) => (
                <option key={icon} value={icon}>
                  {icon}
                </option>
              ))}
            </Select>
            <IconButton size="sm" variant="ghost" label={`Delete ${type.name}`} icon={<Trash2 />} disabled={types.length === 1} onClick={() => void run(() => api.deleteType(type.id))} />
          </li>
        ))}
      </ol>
      <AddForm
        value={name}
        onChange={setName}
        placeholder="New type, e.g. Spike"
        button="Add type"
        max={40}
        onAdd={() => run(() => api.createType(board.id, name.trim(), 'neutral', 'star')).then((ok) => ok && setName(''))}
      />
    </Page>
  )
}

/** A name saved when the field is left (or on Enter); an empty one goes back. */
function NameField({ value, max, label, onSave }: { value: string; max: number; label: string; onSave: (name: string) => void }) {
  const [draft, setDraft] = useState(value)
  useEffect(() => setDraft(value), [value])
  return (
    <input
      className="inline-input"
      value={draft}
      maxLength={max}
      aria-label={label}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => {
        if (draft.trim() && draft.trim() !== value) onSave(draft.trim())
        else setDraft(value)
      }}
      onKeyDown={(event) => event.key === 'Enter' && event.currentTarget.blur()}
    />
  )
}

function AddForm({ value, onChange, placeholder, button, max, onAdd }: { value: string; onChange: (value: string) => void; placeholder: string; button: string; max: number; onAdd: () => void }) {
  return (
    <form
      className="inline-form"
      onSubmit={(event) => {
        event.preventDefault()
        if (value.trim()) onAdd()
      }}
    >
      <input className="inline-input" value={value} maxLength={max} placeholder={placeholder} aria-label={placeholder} onChange={(event) => onChange(event.target.value)} />
      <Button size="sm" type="submit" icon={<Plus />} disabled={!value.trim()}>
        {button}
      </Button>
    </form>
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
