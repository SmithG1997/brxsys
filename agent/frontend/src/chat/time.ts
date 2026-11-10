const MINUTE = 60_000
const DAY = 24 * 60 * MINUTE

/** A session's last activity, short: `now`, `17:48` today, `Mon` this week, then `3 Nov`. */
export function formatSessionTime(iso: string, now: number): string {
  const time = new Date(iso)
  if (now - time.getTime() < MINUTE) return 'now'
  const today = new Date(now)
  if (time.toDateString() === today.toDateString()) {
    return time.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
  }
  if (now - time.getTime() < 6 * DAY) {
    return time.toLocaleDateString(undefined, { weekday: 'short' })
  }
  return time.toLocaleDateString(undefined, {
    day: 'numeric',
    month: 'short',
    year: time.getFullYear() === today.getFullYear() ? undefined : 'numeric',
  })
}
