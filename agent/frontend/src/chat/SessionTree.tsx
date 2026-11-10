import { IconButton, cx } from '@brxsys/ui-kit'
import {
  ChevronDown,
  ChevronRight,
  Folder as FolderIcon,
  FolderOpen,
  FolderPlus,
  Pencil,
  Plus,
  Trash2,
} from '@brxsys/ui-kit/icons'
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type DragEvent,
  type MouseEvent,
  type ReactNode,
} from 'react'
import type { Folder, Session } from '../api'
import { formatSessionTime } from './time'

/** What a row stands for; also what's being dragged. */
export type Item = { kind: 'folder' | 'session'; id: number }

export type SessionTreeProps = {
  folders: Folder[]
  sessions: Session[]
  selected: number | null
  /** Sessions waiting for their reply, shown as working. */
  busy: Set<number>
  /** Sessions whose run waits for the user to approve a call. */
  waiting: Set<number>
  collapsed: Set<number>
  onToggle: (folder: number) => void
  onSelect: (session: number) => void
  onNewSession: () => void
  onCreateFolder: (name: string) => void
  onRename: (item: Item, name: string) => void
  onDelete: (item: Item) => void
  /** Moves an item into a folder, or to the top of the tree (`null`). */
  onMove: (item: Item, folder: number | null) => void
}

/** Pixels per level of nesting. */
const INDENT = 18

export function SessionTree(props: SessionTreeProps) {
  const { folders, sessions, collapsed, onCreateFolder, onMove, onNewSession } = props
  const [creating, setCreating] = useState(false)
  const [editing, setEditing] = useState<Item | null>(null)
  const [dragging, setDragging] = useState<Item | null>(null)
  const [dropTarget, setDropTarget] = useState<number | 'root' | null>(null)
  const now = useNow()

  const tree = useMemo(() => buildTree(folders, sessions), [folders, sessions])

  /** Whether `item` may be dropped into `folder` (null: the top). */
  const canDrop = (item: Item, folder: number | null) => {
    if (item.kind === 'session') {
      return sessions.find((session) => session.id === item.id)?.folder_id !== folder
    }
    if (folders.find((f) => f.id === item.id)?.parent_id === folder) return false
    // A folder can't go into itself or anything inside it.
    return folder === null || !tree.isWithin(folder, item.id)
  }

  const dropProps = (folder: number | null) => ({
    onDragOver: (event: DragEvent) => {
      if (!dragging || !canDrop(dragging, folder)) return
      event.preventDefault()
      event.dataTransfer.dropEffect = 'move'
      setDropTarget(folder ?? 'root')
    },
    onDragLeave: (event: DragEvent) => {
      // Leaving for a child of the same row isn't leaving the row.
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropTarget(null)
    },
    onDrop: (event: DragEvent) => {
      event.preventDefault()
      if (dragging && canDrop(dragging, folder)) onMove(dragging, folder)
      setDragging(null)
      setDropTarget(null)
    },
  })

  const dragProps = (item: Item) => ({
    draggable: editing === null,
    onDragStart: (event: DragEvent) => {
      event.dataTransfer.effectAllowed = 'move'
      // Firefox only starts a drag that carries data.
      event.dataTransfer.setData('text/plain', `${item.kind}:${item.id}`)
      setDragging(item)
    },
    onDragEnd: () => {
      setDragging(null)
      setDropTarget(null)
    },
  })

  const renderLevel = (parent: number | null, depth: number): ReactNode => (
    <>
      {(tree.folders.get(parent) ?? []).map((folder) => {
        const open = !collapsed.has(folder.id)
        const item: Item = { kind: 'folder', id: folder.id }
        return (
          <li key={`f${folder.id}`} role="treeitem" aria-expanded={open}>
            <Row
              depth={depth}
              className={cx('tree-folder', dropTarget === folder.id && 'tree-row--drop')}
              onClick={() => props.onToggle(folder.id)}
              leading={
                <>
                  <span className="tree-chevron">{open ? <ChevronDown /> : <ChevronRight />}</span>
                  <span className={cx('tree-icon', open && 'tree-icon--open')}>
                    {open ? <FolderOpen /> : <FolderIcon />}
                  </span>
                </>
              }
              label={folder.name}
              editing={isSame(editing, item)}
              onRename={(name) => {
                setEditing(null)
                if (name && name !== folder.name) props.onRename(item, name)
              }}
              meta={tree.count(folder.id) || undefined}
              actions={
                <RowActions
                  onRename={() => setEditing(item)}
                  onDelete={() => props.onDelete(item)}
                />
              }
              {...dragProps(item)}
              {...dropProps(folder.id)}
            />
            {open && <ul role="group">{renderLevel(folder.id, depth + 1)}</ul>}
          </li>
        )
      })}
      {(tree.sessions.get(parent) ?? []).map((session) => {
        const item: Item = { kind: 'session', id: session.id }
        const selected = props.selected === session.id
        return (
          <li key={`s${session.id}`} role="treeitem" aria-selected={selected}>
            <Row
              depth={depth}
              className={cx('tree-session', selected && 'tree-session--selected')}
              onClick={() => props.onSelect(session.id)}
              leading={
                <>
                  <span className="tree-chevron" />
                  <span className="tree-icon">
                    <span
                      className={cx(
                        'tree-dot',
                        props.busy.has(session.id) && 'tree-dot--working',
                        props.waiting.has(session.id) && 'tree-dot--waiting',
                      )}
                    />
                  </span>
                </>
              }
              label={session.title}
              editing={isSame(editing, item)}
              onRename={(title) => {
                setEditing(null)
                if (title && title !== session.title) props.onRename(item, title)
              }}
              meta={formatSessionTime(session.updated_at, now)}
              actions={
                <RowActions
                  onRename={() => setEditing(item)}
                  onDelete={() => props.onDelete(item)}
                />
              }
              {...dragProps(item)}
            />
          </li>
        )
      })}
    </>
  )

  const draggedParent =
    dragging?.kind === 'session'
      ? sessions.find((session) => session.id === dragging.id)?.folder_id
      : folders.find((folder) => folder.id === dragging?.id)?.parent_id

  return (
    <aside className="chat-sidebar">
      <div className="chat-sidebar-header">
        <h2>Sessions</h2>
        <IconButton
          variant="ghost"
          size="sm"
          label="New folder"
          icon={<FolderPlus />}
          onClick={() => setCreating(true)}
        />
        <IconButton variant="ghost" size="sm" label="New session" icon={<Plus />} onClick={onNewSession} />
      </div>
      <div className="chat-sidebar-divider" />

      <ul className="tree" role="tree" aria-label="Sessions">
        {creating && (
          <li>
            <Row
              depth={0}
              className="tree-folder"
              leading={
                <>
                  <span className="tree-chevron" />
                  <span className="tree-icon">
                    <FolderIcon />
                  </span>
                </>
              }
              label=""
              editing
              onRename={(name) => {
                setCreating(false)
                if (name) onCreateFolder(name)
              }}
            />
          </li>
        )}
        {renderLevel(null, 0)}
        {dragging && draggedParent != null && (
          <li
            className={cx('tree-drop-root', dropTarget === 'root' && 'tree-drop-root--active')}
            {...dropProps(null)}
          >
            Drop here to move
          </li>
        )}
      </ul>

      <p className="chat-sidebar-hint">Drag sessions onto folders.</p>
    </aside>
  )
}

type RowProps = {
  depth: number
  leading: ReactNode
  label: string
  editing: boolean
  onRename: (name: string) => void
  meta?: ReactNode
  actions?: ReactNode
  className?: string
} & Omit<ComponentProps<'div'>, 'children'>

function Row({
  depth,
  leading,
  label,
  editing,
  onRename,
  meta,
  actions,
  className,
  onClick,
  ...props
}: RowProps) {
  return (
    <div
      className={cx('tree-row', className)}
      style={{ paddingLeft: 8 + depth * INDENT }}
      onClick={editing ? undefined : onClick}
      onKeyDown={(event) => {
        if (!editing && event.key === 'Enter' && event.target === event.currentTarget) {
          onClick?.(event as unknown as MouseEvent<HTMLDivElement>)
        }
      }}
      tabIndex={editing ? -1 : 0}
      {...props}
    >
      {leading}
      {editing ? (
        <NameInput initial={label} onDone={onRename} />
      ) : (
        <>
          <span className="tree-label">{label}</span>
          {meta !== undefined && <span className="tree-meta">{meta}</span>}
          {actions}
        </>
      )}
    </div>
  )
}

function RowActions({ onRename, onDelete }: { onRename: () => void; onDelete: () => void }) {
  return (
    <span className="tree-actions" onClick={(event) => event.stopPropagation()}>
      <IconButton variant="ghost" size="sm" label="Rename" icon={<Pencil />} onClick={onRename} />
      <IconButton variant="ghost" size="sm" label="Delete" icon={<Trash2 />} onClick={onDelete} />
    </span>
  )
}

/** Inline name editing: Enter or leaving saves, Escape cancels (reported as an empty name). */
function NameInput({ initial, onDone }: { initial: string; onDone: (name: string) => void }) {
  const [value, setValue] = useState(initial)
  const done = useRef(false)
  const finish = (name: string) => {
    if (done.current) return
    done.current = true
    onDone(name.trim())
  }
  return (
    <input
      className="tree-input"
      autoFocus
      value={value}
      maxLength={200}
      aria-label="Name"
      onFocus={(event) => event.target.select()}
      onChange={(event) => setValue(event.target.value)}
      onBlur={() => finish(value)}
      onKeyDown={(event) => {
        if (event.key === 'Enter') finish(value)
        if (event.key === 'Escape') finish('')
      }}
      onClick={(event) => event.stopPropagation()}
    />
  )
}

function isSame(a: Item | null, b: Item) {
  return a?.kind === b.kind && a.id === b.id
}

/** Folders and sessions grouped by parent (`null` is the top), plus counts and ancestry. */
function buildTree(folders: Folder[], sessions: Session[]) {
  const childFolders = new Map<number | null, Folder[]>()
  for (const folder of folders) {
    const list = childFolders.get(folder.parent_id) ?? []
    list.push(folder)
    childFolders.set(folder.parent_id, list)
  }
  const childSessions = new Map<number | null, Session[]>()
  for (const session of sessions) {
    const list = childSessions.get(session.folder_id) ?? []
    list.push(session)
    childSessions.set(session.folder_id, list)
  }
  const parents = new Map(folders.map((folder) => [folder.id, folder.parent_id]))

  const counts = new Map<number, number>()
  const count = (folder: number): number => {
    const cached = counts.get(folder)
    if (cached !== undefined) return cached
    const total =
      (childSessions.get(folder)?.length ?? 0) +
      (childFolders.get(folder) ?? []).reduce((sum, child) => sum + count(child.id), 0)
    counts.set(folder, total)
    return total
  }

  /** Whether `folder` is `ancestor` or inside it. */
  const isWithin = (folder: number, ancestor: number) => {
    for (let current: number | null = folder; current !== null; current = parents.get(current) ?? null) {
      if (current === ancestor) return true
    }
    return false
  }

  return { folders: childFolders, sessions: childSessions, count, isWithin }
}

/** The current time, updated every minute, for relative times. */
function useNow() {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60_000)
    return () => window.clearInterval(timer)
  }, [])
  return now
}
