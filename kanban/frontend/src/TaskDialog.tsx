import { Avatar, Button, cx, formatBytes, formatTimeAgo, IconButton, Modal, Select, useToast } from '@brxsys/ui-kit'
import { Check, CornerLeftUp, Link2, Lock, Paperclip, Pencil, Plus, Trash2, X } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { api, attachmentBlob, type Column, type Comment, type TaskDetail, type TaskRef, type TaskType } from './api'
import { Markdown } from './Markdown'
import { MarkdownEditor } from './MarkdownEditor'
import { TaskPicker } from './TaskPicker'
import { TypeIcon, typeOf } from './taskTypes'

type Props = {
  taskId: number | null
  types: TaskType[]
  /** The signed-in user's name, for their own comments. */
  me: string | null
  /** Bumped when something may have changed it, to reload. */
  version: number
  onClose: () => void
  onOpen: (task: number) => void
}

type Picking = 'parent' | 'dependency' | 'subtask' | null

/** A task: its details, description, subtasks, dependencies, files and comments. */
export function TaskDialog({ taskId, types, me, version, onClose, onOpen }: Props) {
  const toast = useToast()
  const [task, setTask] = useState<TaskDetail | null>(null)
  const [columns, setColumns] = useState<Column[]>([])
  const [title, setTitle] = useState('')
  const [description, setDescription] = useState<string | null>(null)
  const [picking, setPicking] = useState<Picking>(null)
  const [newSubtask, setNewSubtask] = useState<string | null>(null)
  const [comment, setComment] = useState('')
  const [editingComment, setEditingComment] = useState<{ id: number; body: string } | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [busy, setBusy] = useState(false)
  const titleFocused = useRef(false)

  const fail = (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })

  // A new task opened: start fresh.
  useEffect(() => {
    setTask(null)
    setDescription(null)
    setPicking(null)
    setNewSubtask(null)
    setComment('')
    setEditingComment(null)
    setConfirmDelete(false)
  }, [taskId])

  // Load, and reload when something changed.
  useEffect(() => {
    if (taskId === null) return
    let live = true
    api.task(taskId).then(
      (loaded) => {
        if (!live) return
        setTask(loaded)
        if (!titleFocused.current) setTitle(loaded.title)
      },
      (err) => {
        if (!live) return
        // Deleted, probably by someone else.
        fail(err)
        onClose()
      },
    )
    return () => {
      live = false
    }
  }, [taskId, version]) // eslint-disable-line react-hooks/exhaustive-deps

  const boardId = task?.board_id
  useEffect(() => {
    if (boardId === undefined) return
    let live = true
    api.board(boardId).then((view) => live && setColumns(view.columns), fail)
    return () => {
      live = false
    }
  }, [boardId, version]) // eslint-disable-line react-hooks/exhaustive-deps

  /** Runs a change, then reloads the task. */
  const act = async (change: () => Promise<unknown>) => {
    try {
      await change()
      if (taskId !== null) setTask(await api.task(taskId))
      return true
    } catch (err) {
      fail(err)
      return false
    }
  }

  const saveTitle = () => {
    titleFocused.current = false
    if (!task) return
    const next = title.trim()
    if (!next) setTitle(task.title)
    else if (next !== task.title) void act(() => api.updateTask(task.id, { title: next }))
  }

  const type = typeOf(types, task?.type_id)

  return (
    <Modal
      open={taskId !== null}
      onClose={onClose}
      className="task-modal"
      title={
        task ? (
          <span className="task-heading">
            <TypeIcon type={type} />
            <span className="task-number">#{task.id}</span>
            <input
              className="task-title-input"
              value={title}
              maxLength={200}
              aria-label="Title"
              onFocus={() => (titleFocused.current = true)}
              onChange={(event) => setTitle(event.target.value)}
              onBlur={saveTitle}
              onKeyDown={(event) => {
                if (event.key === 'Enter') event.currentTarget.blur()
                if (event.key === 'Escape') {
                  event.preventDefault()
                  setTitle(task.title)
                  titleFocused.current = false
                  event.currentTarget.blur()
                }
              }}
            />
          </span>
        ) : (
          'Loading…'
        )
      }
      description={task && `${task.board_name} · added by ${task.created_by} ${formatTimeAgo(task.created_at)}`}
      actions={
        task && (
          <div className="task-actions">
            {confirmDelete ? (
              <>
                <span className="task-delete-note">
                  Delete #{task.id}, its comments and files?{task.subtasks.length > 0 && ' Its subtasks stay.'}
                </span>
                <Button variant="ghost" onClick={() => setConfirmDelete(false)}>
                  Keep it
                </Button>
                <Button
                  variant="danger"
                  loading={busy}
                  onClick={async () => {
                    setBusy(true)
                    try {
                      await api.deleteTask(task.id)
                      toast({ tone: 'green', message: `Deleted #${task.id} “${task.title}”` })
                      onClose()
                    } catch (err) {
                      fail(err)
                    }
                    setBusy(false)
                  }}
                >
                  Delete task
                </Button>
              </>
            ) : (
              <>
                <Button variant="soft-danger" icon={<Trash2 />} onClick={() => setConfirmDelete(true)}>
                  Delete
                </Button>
                <span className="spacer" />
                <Button onClick={onClose}>Close</Button>
              </>
            )}
          </div>
        )
      }
    >
      {task && (
        <div className="task-body">
          <div className="task-main">
            <Section
              title="Description"
              action={
                description === null && (
                  <Button size="sm" variant="ghost" icon={<Pencil />} onClick={() => setDescription(task.description)}>
                    Edit
                  </Button>
                )
              }
            >
              {description !== null ? (
                <MarkdownEditor
                  label="Description"
                  taskId={task.id}
                  value={description}
                  onChange={setDescription}
                  autoFocus
                  rows={10}
                  placeholder="What, why, and what done looks like. Paste screenshots straight in."
                  onError={(message) => toast({ tone: 'rose', message })}
                  onSubmit={() => void act(() => api.updateTask(task.id, { description })).then((ok) => ok && setDescription(null))}
                  actions={
                    <>
                      <Button size="sm" variant="ghost" onClick={() => setDescription(null)}>
                        Cancel
                      </Button>
                      <Button
                        size="sm"
                        variant="primary"
                        onClick={() => void act(() => api.updateTask(task.id, { description })).then((ok) => ok && setDescription(null))}
                      >
                        Save
                      </Button>
                    </>
                  }
                />
              ) : task.description.trim() ? (
                <div className="task-description" onDoubleClick={() => setDescription(task.description)}>
                  <Markdown text={task.description} />
                </div>
              ) : (
                <button type="button" className="task-empty" onClick={() => setDescription('')}>
                  Add a description…
                </button>
              )}
            </Section>

            <Section
              title={`Subtasks${task.subtasks.length ? ` · ${task.subtasks.filter((s) => s.done).length} of ${task.subtasks.length} done` : ''}`}
              action={
                <span className="section-actions">
                  <Button size="sm" variant="ghost" icon={<Link2 />} onClick={() => setPicking('subtask')}>
                    Add existing
                  </Button>
                  <Button size="sm" variant="ghost" icon={<Plus />} onClick={() => setNewSubtask('')}>
                    New
                  </Button>
                </span>
              }
            >
              <RefList
                tasks={task.subtasks}
                types={types}
                onOpen={onOpen}
                empty={newSubtask === null && picking !== 'subtask' ? 'No subtasks. Split the work into tasks that can be done on their own.' : undefined}
                onRemove={(sub) => void act(() => api.updateTask(sub.id, { parent_id: null }))}
                removeLabel="Detach"
              />
              {picking === 'subtask' && (
                <TaskPicker
                  label="Find a task to make a subtask"
                  types={types}
                  exclude={[task.id, ...task.subtasks.map((s) => s.id), ...(task.parent ? [task.parent.id] : [])]}
                  onCancel={() => setPicking(null)}
                  onPick={(picked) => {
                    setPicking(null)
                    void act(() => api.updateTask(picked.id, { parent_id: task.id }))
                  }}
                />
              )}
              {newSubtask !== null && (
                <form
                  className="inline-form"
                  onSubmit={(event) => {
                    event.preventDefault()
                    const title = newSubtask.trim()
                    if (!title) return
                    void act(() =>
                      api.createTask({ board_id: task.board_id, title, parent_id: task.id }),
                    ).then((ok) => ok && setNewSubtask(''))
                  }}
                >
                  <input
                    className="inline-input"
                    autoFocus
                    value={newSubtask}
                    maxLength={200}
                    placeholder="Subtask title, then Enter"
                    aria-label="New subtask"
                    onChange={(event) => setNewSubtask(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === 'Escape') {
                        event.preventDefault()
                        event.stopPropagation()
                        setNewSubtask(null)
                      }
                    }}
                  />
                  <Button size="sm" variant="primary" type="submit" disabled={!newSubtask.trim()}>
                    Add
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => setNewSubtask(null)}>
                    Done
                  </Button>
                </form>
              )}
            </Section>

            <Section title={`Comments${task.comments.length ? ` · ${task.comments.length}` : ''}`}>
              <ol className="comments">
                {task.comments.map((c) => (
                  <CommentItem
                    key={c.id}
                    comment={c}
                    mine={c.author === me}
                    taskId={task.id}
                    editing={editingComment?.id === c.id ? editingComment.body : null}
                    onEdit={(body) => setEditingComment(body === null ? null : { id: c.id, body })}
                    onSave={() =>
                      editingComment &&
                      void act(() => api.updateComment(c.id, editingComment.body)).then((ok) => ok && setEditingComment(null))
                    }
                    onDelete={() => void act(() => api.deleteComment(c.id))}
                    onError={(message) => toast({ tone: 'rose', message })}
                  />
                ))}
              </ol>
              <MarkdownEditor
                label="New comment"
                taskId={task.id}
                value={comment}
                onChange={setComment}
                rows={3}
                placeholder="Write a comment…"
                onError={(message) => toast({ tone: 'rose', message })}
                onSubmit={() => comment.trim() && void act(() => api.comment(task.id, comment)).then((ok) => ok && setComment(''))}
                actions={
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={!comment.trim()}
                    onClick={() => void act(() => api.comment(task.id, comment)).then((ok) => ok && setComment(''))}
                  >
                    Comment
                  </Button>
                }
              />
            </Section>
          </div>

          <aside className="task-side" aria-label="Details">
            <Field label="Type">
              <Select value={task.type_id} aria-label="Type" onChange={(event) => void act(() => api.updateTask(task.id, { type_id: Number(event.target.value) }))}>
                {types.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.name}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label="Column">
              <Select
                value={task.column_id}
                aria-label="Column"
                onChange={(event) => void act(() => api.moveTask(task.id, Number(event.target.value), Number.MAX_SAFE_INTEGER))}
              >
                {columns.map((column) => (
                  <option key={column.id} value={column.id}>
                    {column.name}
                    {column.done ? ' (done)' : ''}
                  </option>
                ))}
              </Select>
            </Field>

            <Field label="Subtask of">
              {task.parent ? (
                <RefList tasks={[task.parent]} types={types} onOpen={onOpen} onRemove={() => void act(() => api.updateTask(task.id, { parent_id: null }))} removeLabel="Detach" />
              ) : picking === 'parent' ? (
                <TaskPicker
                  label="Find the parent task"
                  types={types}
                  exclude={[task.id, ...task.subtasks.map((s) => s.id)]}
                  onCancel={() => setPicking(null)}
                  onPick={(picked) => {
                    setPicking(null)
                    void act(() => api.updateTask(task.id, { parent_id: picked.id }))
                  }}
                />
              ) : (
                <Button size="sm" variant="ghost" icon={<CornerLeftUp />} onClick={() => setPicking('parent')}>
                  Set a parent, e.g. an epic
                </Button>
              )}
            </Field>

            <Field label="Waits on" hint={task.depends_on.some((d) => !d.done) ? 'Not everything it waits on is done.' : undefined}>
              <RefList
                tasks={task.depends_on}
                types={types}
                onOpen={onOpen}
                onRemove={(dep) => void act(() => api.removeDependency(task.id, dep.id))}
                removeLabel="Stop waiting on"
              />
              {picking === 'dependency' ? (
                <TaskPicker
                  label="Find a task it waits on"
                  types={types}
                  exclude={[task.id, ...task.depends_on.map((d) => d.id)]}
                  onCancel={() => setPicking(null)}
                  onPick={(picked) => {
                    setPicking(null)
                    void act(() => api.addDependency(task.id, picked.id))
                  }}
                />
              ) : (
                <Button size="sm" variant="ghost" icon={<Lock />} onClick={() => setPicking('dependency')}>
                  Add a dependency
                </Button>
              )}
            </Field>

            {task.blocks.length > 0 && (
              <Field label="Blocks">
                <RefList tasks={task.blocks} types={types} onOpen={onOpen} />
              </Field>
            )}

            <Field label={`Files${task.attachments.length ? ` · ${task.attachments.length}` : ''}`}>
              <ul className="files">
                {task.attachments.map((file) => (
                  <li key={file.id}>
                    <button
                      type="button"
                      className="file-open"
                      onClick={() => {
                        const tab = window.open('', '_blank')
                        attachmentBlob(file.id).then(
                          (url) => (tab ? (tab.location.href = url) : window.open(url, '_blank')),
                          (err) => {
                            tab?.close()
                            fail(err)
                          },
                        )
                      }}
                    >
                      <Paperclip aria-hidden />
                      <span className="file-name">{file.filename}</span>
                      <span className="file-size">{formatBytes(file.size)}</span>
                    </button>
                    <IconButton
                      size="sm"
                      variant="ghost"
                      label={`Remove ${file.filename}`}
                      icon={<X />}
                      onClick={() => void act(() => api.deleteAttachment(file.id))}
                    />
                  </li>
                ))}
              </ul>
              <FileButton onFiles={(files) => void act(async () => { for (const file of files) await api.upload(task.id, file) })} />
            </Field>
          </aside>
        </div>
      )}
    </Modal>
  )
}

function Section({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="task-section">
      <header>
        <h3>{title}</h3>
        {action}
      </header>
      {children}
    </section>
  )
}

function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="task-field">
      <span className="task-field-label">{label}</span>
      {children}
      {hint && <span className="task-field-hint">{hint}</span>}
    </div>
  )
}

/** Linked tasks: type, number and title, and where they are; done ones ticked. */
function RefList({
  tasks,
  types,
  onOpen,
  onRemove,
  removeLabel,
  empty,
}: {
  tasks: TaskRef[]
  types: TaskType[]
  onOpen: (id: number) => void
  onRemove?: (task: TaskRef) => void
  removeLabel?: string
  empty?: string
}) {
  if (!tasks.length) return empty ? <p className="muted">{empty}</p> : null
  return (
    <ul className="refs">
      {tasks.map((task) => (
        <li key={task.id} className={cx(task.done && 'ref--done')}>
          <button type="button" className="ref-open" onClick={() => onOpen(task.id)}>
            <TypeIcon type={typeOf(types, task.type_id)} />
            <span className="ref-title">
              <span className="ref-number">#{task.id}</span> {task.title}
            </span>
            <span className="ref-where">
              {task.done && <Check aria-label="done" />}
              {task.column_name}
            </span>
          </button>
          {onRemove && (
            <IconButton size="sm" variant="ghost" label={`${removeLabel} #${task.id}`} icon={<X />} onClick={() => onRemove(task)} />
          )}
        </li>
      ))}
    </ul>
  )
}

function CommentItem({
  comment,
  mine,
  taskId,
  editing,
  onEdit,
  onSave,
  onDelete,
  onError,
}: {
  comment: Comment
  mine: boolean
  taskId: number
  editing: string | null
  onEdit: (body: string | null) => void
  onSave: () => void
  onDelete: () => void
  onError: (message: string) => void
}) {
  return (
    <li className="comment">
      <Avatar name={comment.author} size={28} />
      <div className="comment-body">
        <div className="comment-head">
          <strong>{comment.author}</strong>
          <time dateTime={comment.created_at}>{formatTimeAgo(comment.created_at)}</time>
          {comment.updated_at !== comment.created_at && <span className="muted">edited</span>}
          {mine && editing === null && (
            <span className="comment-actions">
              <IconButton size="sm" variant="ghost" label="Edit comment" icon={<Pencil />} onClick={() => onEdit(comment.body)} />
              <IconButton size="sm" variant="ghost" label="Delete comment" icon={<Trash2 />} onClick={onDelete} />
            </span>
          )}
        </div>
        {editing !== null ? (
          <MarkdownEditor
            label="Edit comment"
            taskId={taskId}
            value={editing}
            onChange={onEdit}
            rows={3}
            autoFocus
            onError={onError}
            onSubmit={onSave}
            actions={
              <>
                <Button size="sm" variant="ghost" onClick={() => onEdit(null)}>
                  Cancel
                </Button>
                <Button size="sm" variant="primary" disabled={!editing.trim()} onClick={onSave}>
                  Save
                </Button>
              </>
            }
          />
        ) : (
          <Markdown text={comment.body} />
        )}
      </div>
    </li>
  )
}

function FileButton({ onFiles }: { onFiles: (files: File[]) => void }) {
  const input = useRef<HTMLInputElement>(null)
  return (
    <>
      <Button size="sm" variant="ghost" icon={<Paperclip />} onClick={() => input.current?.click()}>
        Attach a file
      </Button>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        aria-label="Attach a file"
        onChange={(event) => {
          const files = [...(event.target.files ?? [])]
          event.target.value = ''
          if (files.length) onFiles(files)
        }}
      />
    </>
  )
}
