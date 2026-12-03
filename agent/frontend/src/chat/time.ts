import { useEffect, useState } from 'react'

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

/** When a temporary session goes, for the page: `Deleted in 2 days unless saved`. Rounded up, to
 * whole days, or hours on its last day. */
export function formatExpiry(iso: string, now: number): string {
  // `now` from `useNow` can be up to a minute old, and a session touched since then would round up
  // a day too many (`4 days` for a setting of 3), so never earlier than the clock.
  const left = new Date(iso).getTime() - Math.max(now, Date.now())
  const hour = 60 * MINUTE
  // Rounded up with a minute's slack, for a server clock a little ahead of this one. Over a day (an
  // hour) left gives at least two.
  const upTo = (unit: number) => Math.max(2, Math.ceil((left - MINUTE) / unit))
  if (left > DAY) return `Deleted in ${upTo(DAY)} days unless saved`
  if (left > hour) return `Deleted in ${upTo(hour)} hours unless saved`
  return left > 0 ? 'Deleted within the hour unless saved' : 'Deleted soon unless saved'
}

/** The current time, updated every minute, for relative times. */
export function useNow() {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60_000)
    return () => window.clearInterval(timer)
  }, [])
  return now
}
