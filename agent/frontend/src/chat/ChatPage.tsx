import { Banner, Button, EmptyState, Modal, cx, useToast } from '@brxsys/ui-kit'
import { ChevronDown, PanelLeft, Plug, Trash2 } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useId, useRef, useState } from 'react'
import {
  addToReply,
  api,
  isToolResults,
  type Approvals,
  type ContentBlock,
  type Folder,
  type Message,
  type ModelChoice,
  type Provider,
  type RunEvent,
  type Session,
  type ToolResultBlock,
} from '../api'
import { parseCommand } from './commands'
import { Conversation, type Approval } from './Conversation'
import { Dropdown } from './Dropdown'
import { ModelPicker } from './ModelPicker'
import { APPROVALS_LABELS, rememberChoice, resolveChoice, sessionChoice } from './models'
import { SessionTree, type Item } from './SessionTree'
import './chat.css'

const COLLAPSED_KEY = 'agent.collapsed-folders'
/** How often the providers are asked again, so one that's installed, signed in or gone shows up. */
const PROVIDERS_REFRESH_MS = 10_000
/** How often the sessions are asked again, so runs elsewhere and calls waiting there show up. */
const SESSIONS_REFRESH_MS = 5_000
const MAX_TITLE = 60
/** Under the kit's tablet breakpoint the sessions tree is a drawer (see chat.css). */
const DRAWER_MEDIA = '(width < 960px)'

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
  /** The approvals of the next new session: every one starts at normal. */
  const [draftApprovals, setDraftApprovals] = useState<Approvals>('normal')
  /** Runs followed here, by session: the reply so far, and how the last one ended. */
  const [runs, setRuns] = useState<Record<number, Live>>({})
  /** Sessions whose run is being followed, so it's followed once. */
  const following = useRef(new Set<number>())
  const [drawerOpen, setDrawerOpen] = useState(false)
  /** Whether the open drawer has a history entry of its own, which the browser's Back removes. */
  const drawerEntry = useRef(false)
  /** What to do once the drawer's entry is gone, e.g. open the session picked in it. */
  const afterDrawer = useRef<(() => void) | null>(null)
  /** Back was asked for and hasn't happened yet: asking again (a double tap) would leave the page. */
  const drawerClosing = useRef(false)
  const drawerButton = useRef<HTMLButtonElement>(null)
  const drawerId = useId()

  const fail = useCallback(
    (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) }),
    [toast],
  )

  const select = useCallback((id: number | null) => {
    setSelected(id)
    // Replaced, not pushed: the shell's back button shouldn't step through sessions.
    history.replaceState(null, '', id === null ? location.pathname : `#${id}`)
  }, [])

  const openDrawer = () => {
    if (drawerEntry.current) return
    // An entry of its own, so the Back button closes the drawer rather than leaving the page.
    history.pushState(history.state, '', location.href)
    drawerEntry.current = true
    setDrawerOpen(true)
  }

  /** Closes the drawer, then runs `then`. With its history entry, that's once Back has removed it:
   * changing the URL before would change the entry that's going away. */
  const closeDrawer = useCallback((then?: () => void) => {
    if (drawerEntry.current) {
      afterDrawer.current = then ?? null
      if (!drawerClosing.current) {
        drawerClosing.current = true
        history.back()
      }
      return
    }
    setDrawerOpen(false)
    then?.()
  }, [])

  useEffect(() => {
    const onPopState = () => {
      if (!drawerEntry.current) return
      drawerEntry.current = false
      drawerClosing.current = false
      setDrawerOpen(false)
      // The delete confirmation opened from the drawer's menu goes with it, like the tree's own menus.
      setDeleting(null)
      const then = afterDrawer.current
      afterDrawer.current = null
      then?.()
    }
    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [])

  useEffect(() => {
    if (!drawerOpen) return
    document.getElementById(drawerId)?.focus()
    // Escape closes it, unless it's for a field or a dialog in it (renaming, a menu).
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      if (event.target instanceof Element && event.target.closest('input, textarea, dialog')) return
      closeDrawer(() => drawerButton.current?.focus())
    }
    // A frame grown past the breakpoint shows the tree beside the conversation instead.
    const media = window.matchMedia(DRAWER_MEDIA)
    const onMedia = () => !media.matches && closeDrawer()
    document.addEventListener('keydown', onKeyDown)
    media.addEventListener('change', onMedia)
    return () => {
      document.removeEventListener('keydown', onKeyDown)
      media.removeEventListener('change', onMedia)
    }
  }, [drawerOpen, drawerId, closeDrawer])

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
    const timer = window.setInterval(() => {
      api.sessions().then((list) => setSessions(sortSessions(list)), () => {})
    }, SESSIONS_REFRESH_MS)
    return () => window.clearInterval(timer)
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

  const approvals = active === null ? draftApprovals : (activeSession?.approvals ?? 'normal')
  const chooseApprovals = (next: Approvals) => {
    if (active === null || !activeSession) {
      setDraftApprovals(next)
      return
    }
    updateSession({ ...activeSession, approvals: next })
    api.updateSession(active, { approvals: next }).then(updateSession, fail)
  }

  const updateSession = (session: Session) =>
    setSessions((current) => sortSessions((current ?? []).map((s) => (s.id === session.id ? session : s))))

  const updateRun = useCallback((session: number, change: (run: Live) => Live) => {
    setRuns((current) => ({ ...current, [session]: change(current[session] ?? IDLE) }))
  }, [])

  /** Adds a stored message to the session's, if they're the ones shown (and it isn't there yet). */
  const append = useCallback((session: number, message: Message) => {
    setLoaded((current) =>
      current?.session === session && current.messages && !current.messages.some((m) => m.id === message.id)
        ? { ...current, messages: [...current.messages, message] }
        : current,
    )
  }, [])

  /** The messages shown, for telling which ones a run knew about. */
  const shownMessages = useRef(loaded)
  useEffect(() => {
    shownMessages.current = loaded
  }, [loaded])

  /** Follows a run of the session to its end: the stored messages, and the reply as it comes. */
  const follow = useCallback(
    async (session: number, start: () => Promise<AsyncGenerator<RunEvent>>) => {
      if (following.current.has(session)) return
      following.current.add(session)
      const shown = shownMessages.current
      let newest = newestId(shown?.session === session ? (shown.messages ?? []) : [])
      updateRun(session, () => ({ ...IDLE, running: true }))
      try {
        for await (const event of await start()) {
          if (event.type === 'compacting') {
            updateRun(session, (run) => ({ ...run, compacting: true }))
          } else if (event.type === 'compacted') {
            updateRun(session, (run) => ({ ...run, compacting: false, compactError: event.error }))
          } else if (event.type === 'message') {
            newest = Math.max(newest, event.message.id)
            append(session, event.message)
            if (event.message.role === 'assistant') {
              // The reply is stored: it shows as a message now.
              updateRun(session, (run) => ({ ...run, reply: [] }))
            } else {
              // Stored results are in the messages now.
              updateRun(session, (run) => ({ ...run, results: NO_RESULTS, current: null }))
              if (!isToolResults(event.message)) setPending(null)
            }
          } else if (event.type === 'text' || event.type === 'thinking' || event.type === 'tool_use') {
            updateRun(session, (run) => ({ ...run, reply: addToReply(run.reply, event) }))
          } else if (event.type === 'approval') {
            updateRun(session, (run) => ({ ...run, approval: { id: event.id, reason: event.reason } }))
          } else if (event.type === 'tool_start') {
            updateRun(session, (run) => ({ ...run, current: event.id }))
          } else if (event.type === 'tool_result') {
            const result: ToolResultBlock = {
              type: 'tool_result',
              tool_use_id: event.id,
              content: event.content,
              is_error: event.is_error,
            }
            updateRun(session, (run) => ({
              ...run,
              current: run.current === event.id ? null : run.current,
              results: { ...run.results, [event.id]: result },
            }))
          } else if (event.type === 'answered') {
            updateRun(session, (run) => (run.approval?.id === event.id ? { ...run, approval: null } : run))
          } else if (event.type === 'usage') {
            // Shown at once; the list says the same once it's asked again.
            const context = { used: event.used, window: event.window }
            setSessions((current) => current && current.map((s) => (s.id === session ? { ...s, context } : s)))
          } else if (event.type === 'error') {
            updateRun(session, (run) => ({ ...run, error: event.message }))
          }
        }
      } catch (err) {
        updateRun(session, (run) => ({ ...run, error: err instanceof Error ? err.message : String(err) }))
      } finally {
        following.current.delete(session)
        // What failed stays known, for how its error is shown, until a later run adds messages.
        updateRun(session, (run) => ({
          ...IDLE,
          error: run.error,
          compacting: run.error !== null && run.compacting,
          compactError: run.compactError,
          newest,
        }))
        setPending((current) => (current?.session === session ? null : current))
        // Its activity time and running mark changed.
        api.sessions().then((list) => setSessions(sortSessions(list)), () => {})
      }
    },
    [append, updateRun],
  )

  // A session opened while its run goes on (started elsewhere, or before the page was reloaded)
  // follows it from where it is.
  const activeRunning = activeSession?.running ?? false
  useEffect(() => {
    if (active !== null && activeRunning) void follow(active, () => api.follow(active))
  }, [active, activeRunning, follow])

  // A session open here that changed elsewhere loads its messages again, e.g. for a package's message
  // whose run was over before the list could show it running. A run followed meanwhile appends to
  // them, so both are kept.
  const activeUpdated = activeSession?.updated_at
  const seenUpdate = useRef<{ session: number; at: string } | null>(null)
  useEffect(() => {
    if (active === null || activeUpdated === undefined || loadedSession !== active) return
    const seen = seenUpdate.current
    seenUpdate.current = { session: active, at: activeUpdated }
    if (seen?.session !== active || seen.at === activeUpdated) return
    let cancelled = false
    api.messages(active).then(
      (fetched) =>
        !cancelled &&
        setLoaded((current) =>
          current?.session === active && current.messages
            ? { ...current, messages: mergeMessages(current.messages, fetched) }
            : current,
        ),
      () => {},
    )
    return () => {
      cancelled = true
    }
  }, [active, activeUpdated, loadedSession])

  /** Sends a message, or runs the command it is; false when it can't, keeping it in the composer. */
  const submit = (text: string): boolean => {
    const parsed = parseCommand(text)
    if (!parsed) {
      void send(text)
      return true
    }
    switch (parsed.command.name) {
      case 'compact':
        return compact(parsed.args)
    }
  }

  /** Starts compacting the session, with what the summary should focus on. */
  const compact = (instructions: string): boolean => {
    if (!choice) return false
    const said = (messages ?? []).filter((message) => !message.content.some(isCompaction))
    if (active === null || messages === null || said.length === 0 || messages.at(-1)?.content.some(isCompaction)) {
      fail('There’s nothing to compact yet')
      return false
    }
    if (activeRun?.running) {
      fail('Wait for the reply to finish, or stop it, before compacting')
      return false
    }
    const id = active
    void follow(id, () => api.compact(id, instructions, choice))
    return true
  }

  const send = async (text: string) => {
    if (!choice) return
    // While a call waits for approval, a message declines it and says what to do instead.
    const waitingCall = active === null ? null : runs[active]?.approval
    if (active !== null && waitingCall) {
      setPending({ session: active, text })
      api.approve(active, waitingCall.id, false, text).catch((err: unknown) => {
        fail(err)
        setPending(null)
      })
      return
    }
    let session = active
    setPending({ session, text })
    try {
      if (session === null) {
        const created = await api.createSession(titleFrom(text), null, choice, draftApprovals)
        setDraftApprovals('normal')
        setLoaded({ session: created.id, messages: [], error: null })
        setSessions((current) => sortSessions([created, ...(current ?? [])]))
        session = created.id
        select(session)
        setPending({ session, text })
      }
      const id = session
      await follow(id, () => api.send(id, text, choice))
    } catch (err) {
      fail(err)
      setPending(null)
    }
  }

  const stop = () => {
    if (active !== null) api.stop(active).catch(fail)
  }

  const answer = (call: string, approve: boolean) => {
    if (active !== null) api.approve(active, call, approve).catch(fail)
  }

  const activeRun = active === null ? null : runs[active]
  // A failed run's error is out of date once a newer message is there: a later run, e.g. a package's
  // started while this page was elsewhere or before it could follow it, answered since.
  const outdated =
    !!activeRun && !activeRun.running && (messages ?? []).some((message) => message.id > activeRun.newest)
  const busy = new Set([
    ...(sessions ?? []).filter((session) => session.running).map((session) => session.id),
    ...Object.entries(runs)
      .filter(([, run]) => run.running)
      .map(([id]) => Number(id)),
  ])
  // A run followed here knows best; the list may be a few seconds old.
  const waiting = new Set(
    (sessions ?? [])
      .filter((session) => (runs[session.id]?.running ? runs[session.id].approval : session.waiting))
      .map((session) => session.id),
  )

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
          id={drawerId}
          className={cx(drawerOpen && 'chat-sidebar--open')}
          drawerOpen={drawerOpen}
          folders={folders}
          sessions={sessions}
          selected={active}
          busy={busy}
          waiting={waiting}
          collapsed={collapsed}
          onToggle={toggle}
          onSelect={(id) => closeDrawer(() => select(id))}
          onNewSession={() => closeDrawer(() => select(null))}
          onCreateFolder={createFolder}
          onRename={rename}
          onDelete={remove}
          onMove={move}
        />
      )}
      {drawerOpen && <div className="chat-drawer-backdrop" aria-hidden onClick={() => closeDrawer()} />}
      <div className="chat-card">
        {/* On narrow frames only: opens the sessions drawer, named after the session shown. */}
        <header className="chat-header">
          <button
            ref={drawerButton}
            type="button"
            className="chat-header-sessions"
            aria-label={`Sessions: ${activeSession?.title ?? 'New session'}`}
            aria-expanded={drawerOpen}
            aria-controls={drawerId}
            onClick={openDrawer}
          >
            <PanelLeft aria-hidden />
            <span className="chat-header-title">{activeSession?.title ?? 'New session'}</span>
            <ChevronDown aria-hidden />
          </button>
        </header>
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
            reply={activeRun?.running ? activeRun.reply : null}
            runError={outdated ? null : (activeRun?.error ?? null)}
            running={activeRun?.running ?? false}
            compacting={!outdated && (activeRun?.compacting ?? false)}
            compactError={outdated ? null : (activeRun?.compactError ?? null)}
            approval={activeRun?.running ? activeRun.approval : null}
            liveResults={activeRun?.running ? activeRun.results : NO_RESULTS}
            current={activeRun?.running ? activeRun.current : null}
            onSend={submit}
            onStop={stop}
            onAnswer={answer}
            context={activeSession?.context ?? null}
            settings={
              <>
                <ModelPicker providers={providers} choice={choice} onChoose={choose} />
                <Dropdown<Approvals>
                  label="Approvals"
                  value={approvals}
                  options={APPROVALS}
                  onChange={chooseApprovals}
                />
              </>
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

/** The messages of both lists, once each, in the order they were stored. */
function mergeMessages(shown: Message[], fetched: Message[]): Message[] {
  const known = new Set(fetched.map((message) => message.id))
  return [...fetched, ...shown.filter((message) => !known.has(message.id))].sort((a, b) => a.id - b.id)
}

const newestId = (messages: Message[]) => messages.reduce((newest, message) => Math.max(newest, message.id), 0)

/** A run followed on this page. */
type Live = {
  running: boolean
  /** The run compacts the session rather than answering; kept after it when it failed. */
  compacting: boolean
  /** The reply until it's stored; each reply of the run in turn. */
  reply: ContentBlock[]
  /** Why the last run failed. */
  error: string | null
  /** Why the run's last compaction by itself failed (the run went on without it). */
  compactError: string | null
  /** The tool call that waits for the user's approval. */
  approval: Approval | null
  /** The call that runs now; the reply's later calls wait their turn. */
  current: string | null
  /** Results of the reply's calls that finished, by call id, until they're stored. */
  results: Record<string, ToolResultBlock>
  /** The newest message the last run knew of; a newer one makes its error out of date. */
  newest: number
}

const NO_RESULTS: Record<string, ToolResultBlock> = {}

const APPROVALS = (['normal', 'relaxed'] as const).map((value) => ({
  value,
  label: APPROVALS_LABELS[value],
}))

const IDLE: Live = {
  running: false,
  compacting: false,
  reply: [],
  error: null,
  compactError: null,
  approval: null,
  current: null,
  results: NO_RESULTS,
  newest: 0,
}

const isCompaction = (block: ContentBlock) => block.type === 'text' && block.compaction === true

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
