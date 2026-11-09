const UNITS = ['B', 'KB', 'MB', 'GB', 'TB']

/** A byte count for people: `1.8 MB`, `512 KB`, `12 B`. Uses 1024 steps. */
export function formatBytes(bytes: number): string {
  let value = bytes
  let unit = 0
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024
    unit++
  }
  const digits = unit === 0 || value >= 10 ? 0 : 1
  return `${value.toFixed(digits)} ${UNITS[unit]}`
}

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

function plural(count: number, unit: string) {
  return `${count} ${unit}${count === 1 ? '' : 's'} ago`
}

/** How long ago something happened: `just now`, `12 min ago`, `3 hours ago`, `5 days ago`, then the date. */
export function formatTimeAgo(date: Date | string, now: number = Date.now()): string {
  const time = typeof date === 'string' ? new Date(date) : date
  const elapsed = Math.max(0, now - time.getTime())
  if (elapsed < MINUTE) return 'just now'
  if (elapsed < HOUR) return `${Math.floor(elapsed / MINUTE)} min ago`
  if (elapsed < DAY) return plural(Math.floor(elapsed / HOUR), 'hour')
  if (elapsed < 30 * DAY) return plural(Math.floor(elapsed / DAY), 'day')
  const sameYear = time.getFullYear() === new Date(now).getFullYear()
  return `on ${time.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: sameYear ? undefined : 'numeric' })}`
}
