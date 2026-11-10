import { Banner, Button, EmptyState, Modal, useToast } from '@brxsys/ui-kit'
import { Plug, Trash2 } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState } from 'react'
import { api, type Folder, type Message, type ModelChoice, type Provider, type Session } from '../api'
import { Conversation } from './Conversation'
import { ModelPicker } from './ModelPicker'
import { rememberChoice, resolveChoice, sessionChoice } from './models'
import { SessionTree, type Item } from './SessionTree'
import './chat.css'

const COLLAPSED_KEY = 'agent.collapsed-folders'
/** How often the providers are asked again, so one that's installed, signed in or gone shows up. */
const PROVIDERS_REFRESH_MS = 10_000
const MAX_TITLE = 60

export function ChatPage() {
  const toast = useToast()
  const [folders, setFolders] = useState<Folder[] | null>(null)
  const [sessions, setSessions] = useState<Session[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [selected, setSelected] = useState<number | null>(readSelected)
  /** The messages of the session they were loaded for. */
  const [loaded, setLoaded] = useState<Loaded | null>(null)
  const [pending, setPending] = useState<{ session: number | null; text: string } | null>(null)
  const [collapsed, setCollapsed] = useState<Set<number>>(readCollapsed)
  const [deleting, setDeleting] = useState<Session | null>(null)
  /** The providers that can answer, or null while they're asked. */
  const [providers, setProviders] = useState<Provider[] | null>(null)
  /** The model chosen for the next new session, before it exists. */
  const [draft, setDraft] = useState<ModelChoice | null>(null)

  const fail = useCallback(
    (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) }),
    [toast],
  )

  const select = useCallback((id: number | null) => {
    setSelected(id)
    // Replaced, not pushed: the shell's back button shouldn't step through sessions.
    history.replaceState(null, '', id === null ? location.pathname : `#${id}`)
  }, [])

  useEffect(() => {
    Promise.all([api.folders(), api.sessions()]).then(
      ([folders, sessions]) => {
        setFolders(sortFolders(folders))
        setSessions(sessions)
      },
      (err: unknown) => setLoadError(err instanceof Error ? err.message : String(err)),
    )
  }, [])

  useEffect(() => {
    let cancelled = false
    const refresh = () => api.providers().then((list) => !cancelled && setProviders(list))
    void refresh()
    const timer = window.setInterval(() => void refresh(), PROVIDERS_REFRESH_MS)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [])

  // A selected session that doesn't exist (deleted elsewhere, a stale link) shows as a new one.
  const active =
    sessions && selected !== null && !sessions.some((session) => session.id === selected) ? null : selected
  const current = active !== null && loaded?.session === active ? loaded : null
  const messages = active === null ? [] : (current?.messages ?? null)

  // Loads the messages of a session opened from the tree. Sending keeps `loaded` up to date, and a
  // session created here starts out loaded (empty), so neither fetches.
  const loadedSession = loaded?.session
  useEffect(() => {
    if (active === null || active === loadedSession) return
    let cancelled = false
    api.messages(active).then(
      (messages) => !cancelled && setLoaded({ session: active, messages, error: null }),
      (err: unknown) =>
        !cancelled &&
        setLoaded({ session: active, messages: null, error: err instanceof Error ? err.message : String(err) }),
    )
    return () => {
      cancelled = true
    }
  }, [active, loadedSession])

  // The session's model, or what it falls back to among the providers there are now.
  const activeSession = sessions?.find((session) => session.id === active)
  const choice =
    providers && resolveChoice(providers, active === null ? draft : sessionChoice(activeSession))

  const choose = (next: ModelChoice) => {
    rememberChoice(next)
    if (active === null || !activeSession) {
      setDraft(next)
      return
    }
    updateSession({ ...activeSession, ...next })
    api.updateSession(active, next).then(updateSession, fail)
  }

  const updateSession = (session: Session) =>
    setSessions((current) => sortSessions((current ?? []).map((s) => (s.id === session.id ? session : s))))

  const send = async (text: string) => {
    let session = active
    setPending({ session, text })
    try {
      if (session === null) {
        const created = await api.createSession(titleFrom(text), null, choice)
        setLoaded({ session: created.id, messages: [], error: null })
        setSessions((current) => sortSessions([created, ...(current ?? [])]))
        session = created.id
        select(session)
        setPending({ session, text })
      }
      const sent = await api.send(session, text)
      updateSession(sent.session)
      const id = session
      setLoaded((current) => ({
        session: id,
        messages: [...(current?.session === id ? (current.messages ?? []) : []), ...sent.messages],
        error: null,
      }))
    } catch (err) {
      fail(err)
    } finally {
      setPending(null)
    }
  }

  const toggle = (folder: number) =>
    setCollapsed((current) => {
      const next = new Set(current)
      if (!next.delete(folder)) next.add(folder)
      writeCollapsed(next)
      return next
    })

  const createFolder = (name: string) =>
    api.createFolder(name, null).then(
      (folder) => setFolders((current) => sortFolders([...(current ?? []), folder])),
      fail,
    )

  const rename = (item: Item, name: string) => {
    if (item.kind === 'folder') {
      api.updateFolder(item.id, { name }).then(replaceFolder, fail)
    } else {
      api.updateSession(item.id, { title: name }).then(updateSession, fail)
    }
  }

  const move = (item: Item, folder: number | null) => {
    if (item.kind === 'folder') {
      api.updateFolder(item.id, { parent_id: folder }).then(replaceFolder, fail)
    } else {
      api.updateSession(item.id, { folder_id: folder }).then(updateSession, fail)
    }
    // Show where it went.
    if (folder !== null && collapsed.has(folder)) toggle(folder)
  }

  const replaceFolder = (folder: Folder) =>
    setFolders((current) => sortFolders((current ?? []).map((f) => (f.id === folder.id ? folder : f))))

  const remove = (item: Item) => {
    if (item.kind === 'session') {
      setDeleting(sessions?.find((session) => session.id === item.id) ?? null)
      return
    }
    // Nothing is lost: what the folder held moves up to its parent, so reload both lists.
    api
      .deleteFolder(item.id)
      .then(() => Promise.all([api.folders(), api.sessions()]))
      .then(([folders, sessions]) => {
        setFolders(sortFolders(folders))
        setSessions(sessions)
      }, fail)
  }

  const confirmDelete = async () => {
    if (!deleting) return
    try {
      await api.deleteSession(deleting.id)
      setSessions((current) => (current ?? []).filter((session) => session.id !== deleting.id))
      if (active === deleting.id) select(null)
      setDeleting(null)
    } catch (err) {
      fail(err)
    }
  }

  return (
    // The tree sits in the margin left of the card, so the card keeps its full width and stays
    // centered when there's room.
    <div className="chat-page">
      {folders && sessions && (
        <SessionTree
          folders={folders}
          sessions={sessions}
          selected={active}
          busy={pending?.session ?? null}
          collapsed={collapsed}
          onToggle={toggle}
          onSelect={select}
          onNewSession={() => select(null)}
          onCreateFolder={createFolder}
          onRename={rename}
          onDelete={remove}
          onMove={move}
        />
      )}
      <div className="chat-card">
        {loadError ? (
          <Banner className="chat-load-error" title="Couldn't load the sessions">
            {loadError}
          </Banner>
        ) : folders === null || sessions === null || providers === null ? (
          <div className="chat-loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        ) : providers.length === 0 || !choice ? (
          <EmptyState
            className="chat-empty"
            icon={<Plug />}
            title="No model provider"
            description="Install a provider package, such as Claude Code, and sign it in."
          />
        ) : (
          <Conversation
            key={active ?? 'new'}
            messages={messages}
            error={current?.error ?? null}
            pending={pending && pending.session === active ? pending.text : null}
            onSend={(text) => void send(text)}
            settings={
              <ModelPicker providers={providers} choice={choice} onChoose={choose} />
            }
          />
        )}
      </div>

      <Modal
        open={deleting !== null}
        onClose={() => setDeleting(null)}
        icon={<Trash2 />}
        tone="rose"
        title="Delete this session?"
        description={deleting?.title}
        actions={
          <>
            <Button onClick={() => setDeleting(null)}>Cancel</Button>
            <Button variant="danger" onClick={() => void confirmDelete()}>
              Delete
            </Button>
          </>
        }
      />
    </div>
  )
}

type Loaded = { session: number; messages: Message[] | null; error: string | null }

/** A new session's title: the start of its first message. */
function titleFrom(text: string) {
  const line = text.split('\n', 1)[0].trim()
  return line.length > MAX_TITLE ? `${line.slice(0, MAX_TITLE - 1).trimEnd()}…` : line
}

const sortSessions = (sessions: Session[]) =>
  [...sessions].sort((a, b) => b.updated_at.localeCompare(a.updated_at) || b.id - a.id)

const sortFolders = (folders: Folder[]) =>
  [...folders].sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id)

function readSelected(): number | null {
  const id = Number(location.hash.slice(1))
  return Number.isInteger(id) && id > 0 ? id : null
}

function readCollapsed(): Set<number> {
  try {
    const stored = JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? '[]') as unknown
    return new Set(Array.isArray(stored) ? stored.filter((id) => typeof id === 'number') : [])
  } catch {
    return new Set()
  }
}

function writeCollapsed(collapsed: Set<number>) {
  try {
    localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...collapsed]))
  } catch {
    // Only remembered for this visit.
  }
}
