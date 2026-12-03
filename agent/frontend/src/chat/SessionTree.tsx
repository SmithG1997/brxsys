import { Button, IconButton, Modal, cx } from '@brxsys/ui-kit'
import {
  Bookmark,
  BookmarkX,
  ChevronDown,
  ChevronRight,
  Ellipsis,
  Folder as FolderIcon,
  FolderInput,
  FolderOpen,
  FolderPlus,
  Pencil,
  Plus,
  Trash2,
} from '@brxsys/ui-kit/icons'
import {
  useId,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type DragEvent,
  type MouseEvent,
  type ReactNode,
} from 'react'
import type { Folder, Session } from '../api'
import { formatExpiry, formatSessionTime, useNow } from './time'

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
  /** Moves an item into a folder, or to the top of the tree (`null`). Into a folder saves a session. */
  onMove: (item: Item, folder: number | null) => void
  /** Saves a session, or makes it temporary again. */
  onSave: (session: number, saved: boolean) => void
  /** Whether the tree is open as a drawer (narrow frames). Closing it closes its menus too. */
  drawerOpen?: boolean
  id?: string
  className?: string
}

/** Pixels per level of nesting. */
const INDENT = 18

export function SessionTree(props: SessionTreeProps) {
  const { folders, sessions, collapsed, onCreateFolder, onMove, onNewSession } = props
  const [creating, setCreating] = useState(false)
  const [editing, setEditing] = useState<Item | null>(null)
  const [dragging, setDragging] = useState<Item | null>(null)
  const [dropTarget, setDropTarget] = useState<number | 'root' | null>(null)
  /** The item whose actions are open as a menu (on touch screens, from its "⋯" button). */
  const [menu, setMenu] = useState<Item | null>(null)
  /** The item a folder is being picked for, without dragging it. */
  const [moving, setMoving] = useState<Item | null>(null)
  /** Sessions whose subagents are shown under them: none at first. */
  const [unfolded, setUnfolded] = useState<Set<number>>(() => new Set())
  const now = useNow()
  const headingId = useId()

  // The menus are dialogs above the drawer: when the drawer goes (Back, the backdrop), they go
  // with it, so nothing acts on a tree that isn't shown.
  const [wasOpen, setWasOpen] = useState(props.drawerOpen)
  if (wasOpen !== props.drawerOpen) {
    setWasOpen(props.drawerOpen)
    if (!props.drawerOpen) {
      setMenu(null)
      setMoving(null)
    }
  }

  const tree = useMemo(() => buildTree(folders, sessions), [folders, sessions])

  /** Whether `item` may be dropped into `folder` (null: the top). */
  const canDrop = (item: Item, folder: number | null) => {
    if (item.kind === 'session') {
      const session = sessions.find((session) => session.id === item.id)
      // A temporary one is shown under Recent, not in its folder: putting it there saves it.
      if (session && session.saved_at === null && folder !== null) return true
      return session?.folder_id !== folder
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
                  label={folder.name}
                  onRename={() => setEditing(item)}
                  onMove={() => setMoving(item)}
                  onDelete={() => props.onDelete(item)}
                  onMenu={() => setMenu(item)}
                />
              }
              {...dragProps(item)}
              {...dropProps(folder.id)}
            />
            {open && <ul role="group">{renderLevel(folder.id, depth + 1)}</ul>}
          </li>
        )
      })}
      {(tree.sessions.get(parent) ?? []).map((session) => renderSession(session, depth))}
    </>
  )

  /** A session's row, and under it its subagents' when they're unfolded. */
  const renderSession = (session: Session, depth: number): ReactNode => {
    const item: Item = { kind: 'session', id: session.id }
    const selected = props.selected === session.id
    const subagents = tree.subagents.get(session.id) ?? []
    // The selected subagent's parent shows it.
    const open =
      subagents.length > 0 &&
      (unfolded.has(session.id) || subagents.some((subagent) => subagent.id === props.selected))
    const toggle = (event: MouseEvent) => {
      event.stopPropagation()
      setUnfolded((current) => {
        const next = new Set(current)
        if (!next.delete(session.id)) next.add(session.id)
        return next
      })
    }
    const isSubagent = tree.isSubagent(session)
    return (
      <li
        key={`s${session.id}`}
        role="treeitem"
        aria-selected={selected}
        aria-expanded={subagents.length > 0 ? open : undefined}
      >
        <Row
          depth={depth}
          className={cx('tree-session', selected && 'tree-session--selected', isSubagent && 'tree-subagent')}
          title={session.expires_at && !isSubagent ? formatExpiry(session.expires_at, now) : undefined}
          onClick={() => props.onSelect(session.id)}
          leading={
            <>
              {subagents.length > 0 ? (
                <button
                  type="button"
                  className="tree-chevron tree-chevron--button"
                  aria-label={`${open ? 'Hide' : 'Show'} ${subagents.length} ${subagents.length === 1 ? 'subagent' : 'subagents'}`}
                  onClick={toggle}
                  onKeyDown={(event) => event.stopPropagation()}
                >
                  {open ? <ChevronDown /> : <ChevronRight />}
                </button>
              ) : (
                <span className="tree-chevron" />
              )}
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
          meta={
            subagents.length > 0 ? (
              <>
                <span className="tree-count" title={`${subagents.length} subagents`}>
                  {subagents.length}
                </span>
                {formatSessionTime(session.updated_at, now)}
              </>
            ) : (
              formatSessionTime(session.updated_at, now)
            )
          }
          actions={
            <RowActions
              label={session.title}
              onRename={() => setEditing(item)}
              // A subagent stays under its parent: it has no folder of its own, and goes with it.
              onMove={isSubagent ? undefined : () => setMoving(item)}
              saved={isSubagent ? undefined : session.saved_at !== null}
              onSave={() => props.onSave(session.id, session.saved_at === null)}
              onDelete={() => props.onDelete(item)}
              onMenu={() => setMenu(item)}
            />
          }
          {...(isSubagent ? {} : dragProps(item))}
        />
        {open && (
          <ul role="group">{subagents.map((subagent) => renderSession(subagent, depth + 1))}</ul>
        )}
      </li>
    )
  }

  const draggedParent =
    dragging?.kind === 'session'
      ? sessions.find((session) => session.id === dragging.id)?.folder_id
      : folders.find((folder) => folder.id === dragging?.id)?.parent_id

  /** The name of a folder or session, for the menus' titles. */
  const nameOf = (item: Item | null) =>
    item?.kind === 'folder'
      ? folders.find((folder) => folder.id === item.id)?.name
      : sessions.find((session) => session.id === item?.id)?.title

  const isSubagentItem = (item: Item) => {
    const session = item.kind === 'session' ? sessions.find((s) => s.id === item.id) : undefined
    return !!session && tree.isSubagent(session)
  }

  /** The session an item is, unless it's a folder or a subagent: what can be saved. */
  const savable = (item: Item) =>
    item.kind === 'session' && !isSubagentItem(item) ? sessions.find((s) => s.id === item.id) : undefined
  const menuSession = menu ? savable(menu) : undefined

  const hasSaved = creating || tree.folders.has(null) || tree.sessions.has(null)

  /** Runs one of the menu's actions once the menu is closed, so the dialog's focus going back to
   * the "⋯" button doesn't end what the action starts (the rename field takes the focus). */
  const fromMenu = (action: () => void) => () => {
    setMenu(null)
    window.setTimeout(action)
  }

  return (
    <aside className={cx('chat-sidebar', props.className)} id={props.id} tabIndex={-1} aria-label="Sessions">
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
        {tree.recent.length > 0 && (
          <li role="none" className="tree-section">
            <h3 className="tree-heading" id={`${headingId}-recent`}>
              Recent
            </h3>
            <ul role="group" aria-labelledby={`${headingId}-recent`}>
              {tree.recent.map((session) => renderSession(session, 0))}
            </ul>
          </li>
        )}
        {hasSaved && (
          <li role="none" className="tree-section">
            <h3 className="tree-heading" id={`${headingId}-saved`}>
              Saved
            </h3>
            <ul role="group" aria-labelledby={`${headingId}-saved`}>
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
            </ul>
          </li>
        )}
        {dragging && draggedParent != null && (
          <li
            className={cx('tree-drop-root', dropTarget === 'root' && 'tree-drop-root--active')}
            {...dropProps(null)}
          >
            Drop here to move
          </li>
        )}
      </ul>

      <p className="chat-sidebar-hint">Drag sessions onto folders to keep them.</p>

      <Modal
        open={menu !== null}
        onClose={() => setMenu(null)}
        className="tree-menu"
        title={nameOf(menu) ?? ''}
        actions={<Button onClick={() => setMenu(null)}>Cancel</Button>}
      >
        {menu && (
          <ul className="tree-menu-list">
            <li>
              <button type="button" className="tree-menu-option" onClick={fromMenu(() => setEditing(menu))}>
                <Pencil aria-hidden />
                Rename
              </button>
            </li>
            {menuSession && (
              <li>
                <button
                  type="button"
                  className="tree-menu-option"
                  onClick={fromMenu(() => props.onSave(menuSession.id, menuSession.saved_at === null))}
                >
                  {menuSession.saved_at === null ? <Bookmark aria-hidden /> : <BookmarkX aria-hidden />}
                  {menuSession.saved_at === null ? 'Save' : 'Unsave'}
                </button>
              </li>
            )}
            {!isSubagentItem(menu) && (
              <li>
                <button type="button" className="tree-menu-option" onClick={fromMenu(() => setMoving(menu))}>
                  <FolderInput aria-hidden />
                  Move to…
                </button>
              </li>
            )}
            <li>
              <button
                type="button"
                className="tree-menu-option tree-menu-option--danger"
                onClick={fromMenu(() => props.onDelete(menu))}
              >
                <Trash2 aria-hidden />
                Delete
              </button>
            </li>
          </ul>
        )}
      </Modal>

      <Modal
        open={moving !== null}
        onClose={() => setMoving(null)}
        className="tree-move"
        icon={<FolderInput />}
        title="Move to…"
        description={nameOf(moving)}
        actions={<Button onClick={() => setMoving(null)}>Cancel</Button>}
      >
        {moving && (
          <ul className="tree-menu-list" aria-label="Folders">
            {[{ id: null, name: 'Top level', depth: 0 }, ...tree.flat()].map((target) => {
              const allowed = canDrop(moving, target.id)
              return (
                <li key={target.id ?? 'root'}>
                  <button
                    type="button"
                    className="tree-menu-option"
                    style={{ paddingLeft: 10 + target.depth * INDENT }}
                    disabled={!allowed}
                    onClick={() => {
                      setMoving(null)
                      onMove(moving, target.id)
                    }}
                  >
                    {target.id === null ? <FolderOpen aria-hidden /> : <FolderIcon aria-hidden />}
                    <span className="tree-menu-label">{target.name}</span>
                  </button>
                </li>
              )
            })}
          </ul>
        )}
      </Modal>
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

/** The row's actions: buttons shown on hover or keyboard focus, and on touch screens, which have
 * no hover, a "⋯" button that's always there and opens them as a menu. */
function RowActions({
  label,
  onRename,
  onMove,
  saved,
  onSave,
  onDelete,
  onMenu,
}: {
  label: string
  onRename: () => void
  /** Left out for what can't move. */
  onMove?: () => void
  /** Whether the session is saved; left out for what can't be saved (folders, subagents). */
  saved?: boolean
  onSave?: () => void
  onDelete: () => void
  onMenu: () => void
}) {
  return (
    <>
      <span className="tree-actions" onClick={(event) => event.stopPropagation()}>
        {saved !== undefined && (
          <IconButton
            variant="ghost"
            size="sm"
            label={saved ? 'Unsave' : 'Save'}
            icon={saved ? <BookmarkX /> : <Bookmark />}
            onClick={onSave}
          />
        )}
        <IconButton variant="ghost" size="sm" label="Rename" icon={<Pencil />} onClick={onRename} />
        {onMove && <IconButton variant="ghost" size="sm" label="Move to…" icon={<FolderInput />} onClick={onMove} />}
        <IconButton variant="ghost" size="sm" label="Delete" icon={<Trash2 />} onClick={onDelete} />
      </span>
      <span className="tree-more" onClick={(event) => event.stopPropagation()}>
        <IconButton variant="ghost" size="sm" label={`Actions for ${label}`} icon={<Ellipsis />} onClick={onMenu} />
      </span>
    </>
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
  // Subagents go under their parent, when it's there; the others by folder.
  const ids = new Set(sessions.map((session) => session.id))
  const isSubagent = (session: Session) => session.parent_id !== null && ids.has(session.parent_id)
  const childSessions = new Map<number | null, Session[]>()
  const subagents = new Map<number, Session[]>()
  /** The temporary sessions, in the list's order (newest first), whatever their folder. */
  const recent: Session[] = []
  for (const session of sessions) {
    if (isSubagent(session)) {
      const list = subagents.get(session.parent_id!) ?? []
      list.push(session)
      subagents.set(session.parent_id!, list)
      continue
    }
    if (session.saved_at === null) {
      recent.push(session)
      continue
    }
    const list = childSessions.get(session.folder_id) ?? []
    list.push(session)
    childSessions.set(session.folder_id, list)
  }
  // In the order they were started.
  for (const list of subagents.values()) list.sort((a, b) => a.id - b.id)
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

  /** Every folder in the tree's order, with its depth, for picking one. */
  const flat = () => {
    const list: { id: number; name: string; depth: number }[] = []
    const visit = (parent: number | null, depth: number) => {
      for (const folder of childFolders.get(parent) ?? []) {
        list.push({ id: folder.id, name: folder.name, depth: depth + 1 })
        visit(folder.id, depth + 1)
      }
    }
    visit(null, 0)
    return list
  }

  return { folders: childFolders, sessions: childSessions, recent, subagents, isSubagent, count, isWithin, flat }
}
