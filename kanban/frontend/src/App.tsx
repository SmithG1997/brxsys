import { Banner, Button, EmptyState, PageHeader, Pill, useToast } from '@brxsys/ui-kit'
import { Activity, LockKeyhole } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { api, watchBoard, type BoardEvent, type Card, type Snapshot } from './api'
import { ActivityPanel } from './ActivityPanel'
import { BoardView } from './BoardView'
import { CardDialog } from './CardDialog'
import { session } from './session'

export default function App() {
  const sessionState = useSyncExternalStore(session.subscribe, session.getState)
  const toast = useToast()
  const [board, setBoard] = useState<Snapshot | null>(null)
  const [events, setEvents] = useState<BoardEvent[]>([])
  const [error, setError] = useState<string | null>(null)
  const [live, setLive] = useState(false)
  const [showActivity, setShowActivity] = useState(false)
  const [openCard, setOpenCard] = useState<number | null>(null)

  // Loads are numbered so a slow, older answer can't overwrite a newer one.
  const loads = useRef(0)
  const reload = useCallback(async () => {
    const load = ++loads.current
    try {
      const [snapshot, recent] = await Promise.all([api.board(), api.events()])
      if (load !== loads.current) return
      setBoard(snapshot)
      setEvents(recent)
      setError(null)
    } catch (err) {
      if (load === loads.current) setError(err instanceof Error ? err.message : String(err))
    }
  }, [])

  // Every change anyone makes comes back as an event; the board is reloaded then, so all open
  // pages show the same thing.
  const anonymous = sessionState.status === 'anonymous'
  useEffect(() => {
    if (anonymous) return
    const abort = new AbortController()
    void watchBoard(() => void reload(), setLive, abort.signal)
    return () => abort.abort()
  }, [anonymous, reload])

  const fail = (err: unknown) => {
    toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })
    void reload()
  }

  /** Moves the card on the page right away, then on the server. */
  const move = (card: Card, columnId: number, index: number) => {
    setBoard((current) => current && moveLocally(current, card.id, columnId, index))
    api.moveCard(card.id, columnId, index).catch(fail)
  }

  if (anonymous) {
    return (
      <main className="page">
        <EmptyState
          icon={<LockKeyhole />}
          title="Open the board in brxsys"
          description="The board needs to know who you are, which the system tells it when it's opened as one of its pages."
        />
      </main>
    )
  }

  const card = board?.cards.find((card) => card.id === openCard) ?? null

  return (
    <main className="page">
      <PageHeader
        title="Pipeline"
        description={
          board ? (
            <>
              <strong>{board.cards.length} {board.cards.length === 1 ? 'card' : 'cards'}.</strong> Drag them
              between stages; everyone sees changes as they happen.
            </>
          ) : (
            'Loading the board…'
          )
        }
        actions={
          <>
            <Pill tone={live ? 'green' : 'neutral'} dot title={live ? 'Changes show up live' : 'Reconnecting'}>
              {live ? 'Live' : 'Offline'}
            </Pill>
            <Button
              variant={showActivity ? 'soft' : 'default'}
              icon={<Activity />}
              aria-pressed={showActivity}
              onClick={() => setShowActivity((shown) => !shown)}
            >
              Activity
            </Button>
          </>
        }
      />
      {error && (
        <Banner
          title="Couldn't load the board"
          actions={
            <Button size="sm" onClick={() => void reload()}>
              Retry
            </Button>
          }
        >
          {error}
        </Banner>
      )}
      <div className="workspace">
        {board && (
          <BoardView
            board={board}
            onMove={move}
            onOpen={(card) => setOpenCard(card.id)}
            onCreate={(columnId, title) => api.createCard(columnId, title).then(() => reload(), fail)}
          />
        )}
        {showActivity && board && <ActivityPanel events={events} columns={board.columns} />}
      </div>
      {board && (
        <CardDialog
          card={card}
          columns={board.columns}
          onClose={() => setOpenCard(null)}
          onSave={async (changes) => {
            if (!card) return
            try {
              await api.updateCard(card.id, changes)
              setOpenCard(null)
            } catch (err) {
              fail(err)
            }
          }}
          onMove={(columnId) => card && move(card, columnId, Number.MAX_SAFE_INTEGER)}
          onDelete={async () => {
            if (!card) return
            try {
              await api.deleteCard(card.id)
              setOpenCard(null)
              toast({ tone: 'green', message: `Deleted “${card.title}”` })
            } catch (err) {
              fail(err)
            }
          }}
        />
      )}
    </main>
  )
}

/** The board with a card moved to `index` in a column, as the server will have it. */
function moveLocally(board: Snapshot, cardId: number, columnId: number, index: number): Snapshot {
  const card = board.cards.find((card) => card.id === cardId)
  if (!card) return board
  const target = board.cards
    .filter((other) => other.column_id === columnId && other.id !== cardId)
    .sort((a, b) => a.position - b.position)
  target.splice(Math.min(index, target.length), 0, { ...card, column_id: columnId })
  const positions = new Map(target.map((card, position) => [card.id, position]))
  if (card.column_id !== columnId) {
    // Close the gap it left.
    board.cards
      .filter((other) => other.column_id === card.column_id && other.id !== cardId)
      .sort((a, b) => a.position - b.position)
      .forEach((card, position) => positions.set(card.id, position))
  }
  return {
    ...board,
    cards: board.cards.map((other) =>
      other.id === cardId
        ? { ...other, column_id: columnId, position: positions.get(cardId)! }
        : positions.has(other.id)
          ? { ...other, position: positions.get(other.id)! }
          : other,
    ),
  }
}
