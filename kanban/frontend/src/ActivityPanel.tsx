import { formatTimeAgo } from '@brxsys/ui-kit'
import type { BoardEvent } from './api'

/** The board's latest events, newest first. Automations will react to these same events. */
export function ActivityPanel({ events }: { events: BoardEvent[] }) {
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
                <strong>{event.actor}</strong> {event.summary}
              </span>
              <time dateTime={event.at}>{formatTimeAgo(event.at)}</time>
            </li>
          ))}
        </ol>
      )}
    </aside>
  )
}
