import { formatTimeAgo } from '@brxsys/ui-kit'
import type { BoardEvent, Column } from './api'

/** The board's latest events, newest first. Automations will react to these same events. */
export function ActivityPanel({ events, columns }: { events: BoardEvent[]; columns: Column[] }) {
  const columnName = (id: unknown) => columns.find((column) => column.id === id)?.name ?? 'a removed stage'

  const describe = (event: BoardEvent) => {
    const card = `#${event.card_id}`
    switch (event.kind) {
      case 'created':
        return `added ${card} to ${columnName(event.data.column_id)}`
      case 'updated':
        return `edited the ${(event.data.fields as string[] | undefined)?.join(' and ') ?? 'details'} of ${card}`
      case 'moved':
        return event.data.from_column === event.data.to_column
          ? `reordered ${card} in ${columnName(event.data.to_column)}`
          : `moved ${card} from ${columnName(event.data.from_column)} to ${columnName(event.data.to_column)}`
      case 'deleted':
        return `deleted ${card} “${String(event.data.title ?? '')}”`
      default:
        return `${event.kind} ${card}`
    }
  }

  return (
    <aside className="activity" aria-label="Activity">
      <h2>Activity</h2>
      {events.length === 0 ? (
        <p className="activity-empty">Nothing has happened yet.</p>
      ) : (
        <ol>
          {events.map((event) => (
            <li key={event.id}>
              <span>
                <strong>{event.actor}</strong> {describe(event)}
              </span>
              <time dateTime={event.at}>{formatTimeAgo(event.at)}</time>
            </li>
          ))}
        </ol>
      )}
    </aside>
  )
}
