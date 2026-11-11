import { IconButton, cx } from '@brxsys/ui-kit'
import {
  ChevronDown,
  ChevronRight,
  Folder as FolderIcon,
  FolderOpen,
  FolderPlus,
  Pencil,
  Plus,
  Settings,
  SquareKanban,
  Trash2,
} from '@brxsys/ui-kit/icons'
import { useMemo, useRef, useState, type ComponentProps, type DragEvent, type MouseEvent, type ReactNode } from 'react'
import type { Board, Folder } from './api'

/** What a row stands for; also what's being dragged. */
export type Item = { kind: 'folder' | 'board'; id: number }

type Props = {
  folders: Folder[]
  boards: Board[]
  selected: number | null
  collapsed: Set<number>
  onToggle: (folder: number) => void
  onSelect: (board: number) => void
  onCreateFolder: (name: string, parent: number | null) => void
  onCreateBoard: (name: string, folder: number | null) => void
  onRename: (item: Item, name: string) => void
  onDelete: (item: Item) => void
  /** Moves an item into a folder, or to the top of the tree (`null`). */
  onMove: (item: Item, folder: number | null) => void
  /** Opens the settings for every board. */
  onOpenSettings: () => void
}

/** Pixels per level of nesting. */
const INDENT = 18

/** Where a new folder or board is being named: in a folder, or at the top. */
type Creating = { kind: 'folder' | 'board'; parent: number | null }

/** Projects: a tree of folders with boards in them, like the agent's sessions. */
export function Sidebar(props: Props) {
  const { folders, boards, collapsed, onMove } = props
  const [creating, setCreating] = useState<Creating | null>(null)
  const [editing, setEditing] = useState<Item | null>(null)
  const [dragging, setDragging] = useState<Item | null>(null)
  const [dropTarget, setDropTarget] = useState<number | 'root' | null>(null)
  const tree = useMemo(() => buildTree(folders, boards), [folders, boards])

  const canDrop = (item: Item, folder: number | null) => {
    if (item.kind === 'board') return boards.find((board) => board.id === item.id)?.folder_id !== folder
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

  /** The row naming a new folder or board, where it's being created. */
  const newRow = (parent: number | null, depth: number) =>
    creating?.parent === parent && (
      <li>
        <Row
          depth={depth}
          className={creating.kind === 'folder' ? 'tree-folder' : 'tree-board'}
          leading={
            <>
              <span className="tree-chevron" />
              <span className="tree-icon">{creating.kind === 'folder' ? <FolderIcon /> : <SquareKanban />}</span>
            </>
          }
          label=""
          placeholder={creating.kind === 'folder' ? 'Folder name' : 'Board name'}
          editing
          onRename={(name) => {
            const done = creating
            setCreating(null)
            if (!name) return
            if (done.kind === 'folder') props.onCreateFolder(name, done.parent)
            else props.onCreateBoard(name, done.parent)
          }}
        />
      </li>
    )

  const renderLevel = (parent: number | null, depth: number): ReactNode => (
    <>
      {newRow(parent, depth)}
      {(tree.folders.get(parent) ?? []).map((folder) => {
        const open = !collapsed.has(folder.id) || creating?.parent === folder.id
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
                  <span className={cx('tree-icon', open && 'tree-icon--open')}>{open ? <FolderOpen /> : <FolderIcon />}</span>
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
                  onAdd={() => setCreating({ kind: 'board', parent: folder.id })}
                  onRename={() => setEditing(item)}
                  onDelete={() => props.onDelete(item)}
                  name={folder.name}
                />
              }
              {...dragProps(item)}
              {...dropProps(folder.id)}
            />
            {open && <ul role="group">{renderLevel(folder.id, depth + 1)}</ul>}
          </li>
        )
      })}
      {(tree.boards.get(parent) ?? []).map((board) => {
        const item: Item = { kind: 'board', id: board.id }
        const selected = props.selected === board.id
        return (
          <li key={`b${board.id}`} role="treeitem" aria-selected={selected}>
            <Row
              depth={depth}
              className={cx('tree-board', selected && 'tree-board--selected')}
              onClick={() => props.onSelect(board.id)}
              leading={
                <>
                  <span className="tree-chevron" />
                  <span className={cx('tree-icon board-tile', `bx-tone-${board.color}`)}>
                    <SquareKanban />
                  </span>
                </>
              }
              label={board.name}
              editing={isSame(editing, item)}
              onRename={(name) => {
                setEditing(null)
                if (name && name !== board.name) props.onRename(item, name)
              }}
              actions={<RowActions onRename={() => setEditing(item)} onDelete={() => props.onDelete(item)} name={board.name} />}
              {...dragProps(item)}
            />
          </li>
        )
      })}
    </>
  )

  const draggedParent =
    dragging?.kind === 'board'
      ? boards.find((board) => board.id === dragging.id)?.folder_id
      : folders.find((folder) => folder.id === dragging?.id)?.parent_id

  return (
    <aside className="kb-sidebar" aria-label="Projects">
      <div className="kb-sidebar-header">
        <h2>Projects</h2>
        <IconButton variant="ghost" size="sm" label="New folder" icon={<FolderPlus />} onClick={() => setCreating({ kind: 'folder', parent: null })} />
        <IconButton variant="ghost" size="sm" label="New board" icon={<Plus />} onClick={() => setCreating({ kind: 'board', parent: null })} />
      </div>
      <div className="kb-sidebar-divider" />

      <ul className="tree" role="tree" aria-label="Folders and boards">
        {renderLevel(null, 0)}
        {dragging && draggedParent != null && (
          <li className={cx('tree-drop-root', dropTarget === 'root' && 'tree-drop-root--active')} {...dropProps(null)}>
            Drop here to move to the top
          </li>
        )}
      </ul>
      {!folders.length && !boards.length && !creating && (
        <p className="kb-sidebar-empty">No boards yet. Make a folder for a project, then add boards to it.</p>
      )}

      <div className="kb-sidebar-footer">
        <p className="kb-sidebar-hint">Drag boards and folders onto folders.</p>
        <button type="button" className="kb-sidebar-link" onClick={props.onOpenSettings}>
          <Settings aria-hidden />
          Kanban settings
        </button>
      </div>
    </aside>
  )
}

type RowProps = {
  depth: number
  leading: ReactNode
  label: string
  placeholder?: string
  editing: boolean
  onRename: (name: string) => void
  meta?: ReactNode
  actions?: ReactNode
  className?: string
} & Omit<ComponentProps<'div'>, 'children'>

function Row({ depth, leading, label, placeholder, editing, onRename, meta, actions, className, onClick, ...props }: RowProps) {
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
        <NameInput initial={label} placeholder={placeholder} onDone={onRename} />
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

function RowActions({ name, onAdd, onRename, onDelete }: { name: string; onAdd?: () => void; onRename: () => void; onDelete: () => void }) {
  return (
    <span className="tree-actions" onClick={(event) => event.stopPropagation()}>
      {onAdd && <IconButton variant="ghost" size="sm" label={`New board in ${name}`} icon={<Plus />} onClick={onAdd} />}
      <IconButton variant="ghost" size="sm" label={`Rename ${name}`} icon={<Pencil />} onClick={onRename} />
      <IconButton variant="ghost" size="sm" label={`Delete ${name}`} icon={<Trash2 />} onClick={onDelete} />
    </span>
  )
}

/** Inline name editing: Enter or leaving saves, Escape cancels (reported as an empty name). */
function NameInput({ initial, placeholder, onDone }: { initial: string; placeholder?: string; onDone: (name: string) => void }) {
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
      maxLength={100}
      placeholder={placeholder}
      aria-label={placeholder ?? 'Name'}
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

/** Folders and boards grouped by parent (`null` is the top), plus counts and ancestry. */
function buildTree(folders: Folder[], boards: Board[]) {
  const childFolders = new Map<number | null, Folder[]>()
  for (const folder of folders) childFolders.set(folder.parent_id, [...(childFolders.get(folder.parent_id) ?? []), folder])
  const childBoards = new Map<number | null, Board[]>()
  for (const board of boards) childBoards.set(board.folder_id, [...(childBoards.get(board.folder_id) ?? []), board])
  const parents = new Map(folders.map((folder) => [folder.id, folder.parent_id]))

  const counts = new Map<number, number>()
  const count = (folder: number): number => {
    const cached = counts.get(folder)
    if (cached !== undefined) return cached
    const total =
      (childBoards.get(folder)?.length ?? 0) +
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

  return { folders: childFolders, boards: childBoards, count, isWithin }
}
