import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { ApiError } from '../api'
import { useAuth } from '../auth/AuthContext'
import { onPushArrived } from '../push'
import {
  NotificationsContext,
  type Notification,
  type NotificationList,
  type NotificationsContextValue,
} from './notifications'

/** How often the list is loaded again while the page is visible. */
const POLL_MS = 60_000

function message(err: unknown) {
  return err instanceof Error ? err.message : String(err)
}

/**
 * Loads the signed-in user's notifications for the bell and keeps them fresh: on start, when the
 * window gets focus or becomes visible, every minute while it's visible, and right away when the
 * service worker says a push arrived.
 */
export function NotificationsProvider({ children }: { children: ReactNode }) {
  const { authFetch } = useAuth()
  const [notifications, setNotifications] = useState<Notification[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  // Only the newest load counts, and none started before a change made here: an older answer
  // could bring back a notification just cleared.
  const generation = useRef(0)

  const refresh = useCallback(() => {
    const current = ++generation.current
    authFetch<NotificationList>('/api/notifications').then(
      (list) => {
        if (current !== generation.current) return
        setNotifications(list.notifications)
        setError(null)
      },
      (err: unknown) => {
        if (current === generation.current) setError(message(err))
      },
    )
  }, [authFetch])

  /** Changes the list here, dropping loads under way. */
  const update = useCallback((change: (list: Notification[]) => Notification[]) => {
    generation.current++
    setNotifications((list) => change(list ?? []))
  }, [])

  useEffect(() => {
    refresh()
    const whenVisible = () => {
      if (document.visibilityState === 'visible') refresh()
    }
    const timer = window.setInterval(whenVisible, POLL_MS)
    window.addEventListener('focus', refresh)
    document.addEventListener('visibilitychange', whenVisible)
    const stopListening = onPushArrived(refresh)
    return () => {
      window.clearInterval(timer)
      window.removeEventListener('focus', refresh)
      document.removeEventListener('visibilitychange', whenVisible)
      stopListening()
    }
  }, [refresh])

  const markSeen = useCallback(
    async (ids: number[]) => {
      if (ids.length === 0) return
      await authFetch('/api/notifications/seen', { method: 'POST', body: { ids } })
      const now = new Date().toISOString()
      const marked = new Set(ids)
      update((list) =>
        list.map((notification) =>
          marked.has(notification.id) && notification.seen_at === null
            ? { ...notification, seen_at: now }
            : notification,
        ),
      )
    },
    [authFetch, update],
  )

  const remove = useCallback(
    async (id: number) => {
      try {
        await authFetch(`/api/notifications/${id}`, { method: 'DELETE' })
      } catch (err) {
        // Gone already (cleared in another window, or expired): that's what was asked.
        if (!(err instanceof ApiError && err.status === 404)) throw err
      }
      update((list) => list.filter((notification) => notification.id !== id))
    },
    [authFetch, update],
  )

  const clearAll = useCallback(async () => {
    await authFetch('/api/notifications', { method: 'DELETE' })
    update(() => [])
  }, [authFetch, update])

  // The list has all of them, so its count is the server's `unseen`, also after a change here.
  const unseen = notifications?.filter((notification) => notification.seen_at === null).length ?? 0

  const value = useMemo<NotificationsContextValue>(
    () => ({ notifications, unseen, error, refresh, markSeen, remove, clearAll }),
    [notifications, unseen, error, refresh, markSeen, remove, clearAll],
  )

  return <NotificationsContext value={value}>{children}</NotificationsContext>
}
