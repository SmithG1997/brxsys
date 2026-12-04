// The notification center's data: the user's notifications from `GET /api/notifications`
// (`notifications/history.rs`), kept for 3 days.

import { createContext, use } from 'react'

export type Notification = {
  id: number
  title: string
  body: string | null
  url: string | null
  tag: string | null
  created_at: string
  seen_at: string | null
}

export type NotificationList = {
  /** Newest first. */
  notifications: Notification[]
  unseen: number
}

export type NotificationsContextValue = {
  /** Null until the first load. */
  notifications: Notification[] | null
  unseen: number
  /** Why the last load failed, if it did. */
  error: string | null
  /** Loads the list again. */
  refresh: () => void
  /** Marks these as seen. */
  markSeen: (ids: number[]) => Promise<void>
  /** Clears one. */
  remove: (id: number) => Promise<void>
  /** Clears all. */
  clearAll: () => Promise<void>
}

export const NotificationsContext = createContext<NotificationsContextValue | null>(null)

export function useNotifications(): NotificationsContextValue {
  const value = use(NotificationsContext)
  if (!value) throw new Error('useNotifications must be used inside <NotificationsProvider>')
  return value
}

/** Where a notification leads: a URL of brxsys itself, shown in the shell, or another site. */
export type NotificationLink = { kind: 'app'; path: string } | { kind: 'external'; href: string }

/**
 * Where clicking a notification with `url` goes, as the service worker opens a tapped one
 * (`openUrl` in `public/sw.js`): a path or a URL of this origin opens in the shell, an http(s) URL
 * elsewhere in a new tab. No url (or only whitespace), or one of another scheme, isn't a link.
 */
export function notificationLink(
  url: string | null,
  origin: string = window.location.origin,
): NotificationLink | null {
  const trimmed = url?.trim()
  if (!trimmed) return null
  let target: URL
  try {
    target = new URL(trimmed, origin)
  } catch {
    return null
  }
  if (target.protocol !== 'https:' && target.protocol !== 'http:') return null
  if (target.origin !== origin) return { kind: 'external', href: target.href }
  return { kind: 'app', path: target.pathname + target.search + target.hash }
}

/** The bell's badge: the unseen count, capped, or nothing for none. */
export function badgeText(unseen: number): string | null {
  if (unseen <= 0) return null
  return unseen > 99 ? '99+' : String(unseen)
}
