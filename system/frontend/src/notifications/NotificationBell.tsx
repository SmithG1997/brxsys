import { IconButton, LinkButton, cx, formatTimeAgo } from '@brxsys/ui-kit'
import { Bell, BellOff, X } from '@brxsys/ui-kit/icons'
import { useEffect, useId, useRef, useState, type MouseEvent, type RefObject } from 'react'
import { navigate } from '../router'
import {
  badgeText,
  notificationLink,
  useNotifications,
  type Notification,
} from './notifications'

function message(err: unknown) {
  return err instanceof Error ? err.message : String(err)
}

/** Drops the clicks of the next `ms` milliseconds, besides the one being handled now. */
function swallowClicks(ms: number) {
  const until = performance.now() + ms
  const onClick = (event: Event) => {
    if (performance.now() > until) return
    event.preventDefault()
    event.stopPropagation()
  }
  document.addEventListener('click', onClick, true)
  window.setTimeout(() => document.removeEventListener('click', onClick, true), ms)
}

/**
 * The bell in the top bar: its badge counts the unseen notifications, and it opens the
 * notification center, as a popover under it, or as a full-screen sheet with `sheet` (phones).
 */
export function NotificationBell({ sheet = false }: { sheet?: boolean }) {
  const { unseen } = useNotifications()
  const [open, setOpen] = useState(false)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const panelId = useId()
  const badge = badgeText(unseen)

  // Whether the bell gets focus back once the panel is gone.
  const focusBell = useRef(false)

  const close = (returnFocus: boolean) => {
    focusBell.current = returnFocus
    setOpen(false)
  }

  // After the panel's own cleanup has closed its <dialog>: while the modal sheet is open, the rest
  // of the page is inert and can't take focus.
  useEffect(() => {
    if (open || !focusBell.current) return
    focusBell.current = false
    buttonRef.current?.focus()
  }, [open])

  return (
    <div className="notif-anchor">
      <IconButton
        ref={buttonRef}
        variant={open && !sheet ? 'default' : 'ghost'}
        label={unseen > 0 ? `Notifications, ${unseen} unseen` : 'Notifications'}
        icon={
          <span className="notif-bell">
            <Bell />
            {badge && (
              <span className="notif-badge" aria-hidden>
                {badge}
              </span>
            )}
          </span>
        }
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={() => (open ? close(false) : setOpen(true))}
      />
      {open && (
        <NotificationPanel id={panelId} sheet={sheet} bell={buttonRef} onClose={close} />
      )}
    </div>
  )
}

/**
 * The open notification center: a non-modal popover, or a modal full-screen sheet. Focus moves
 * into it, Escape closes it (and Android's back, for the modal sheet), and so does a click outside
 * the popover, also into a package's iframe (the window loses focus then). Opening it marks what it
 * shows as seen; the dots stay on those until it closes, so it's clear which are new.
 */
function NotificationPanel({
  id,
  sheet,
  bell,
  onClose,
}: {
  id: string
  sheet: boolean
  bell: RefObject<HTMLButtonElement | null>
  onClose: (returnFocus: boolean) => void
}) {
  const { notifications, error, refresh, markSeen, remove, clearAll } = useNotifications()
  const dialogRef = useRef<HTMLDialogElement>(null)
  const titleId = useId()
  // The ones unseen while it's been open: they keep their dot until it closes.
  const [fresh, setFresh] = useState<ReadonlySet<number>>(() => new Set())
  const [actionError, setActionError] = useState<string | null>(null)
  const latestOnClose = useRef(onClose)
  useEffect(() => {
    latestOnClose.current = onClose
  })

  useEffect(() => {
    const dialog = dialogRef.current!
    if (sheet) dialog.showModal()
    else dialog.show()
    dialog.focus()
    refresh()
    return () => dialog.close()
  }, [sheet, refresh])

  const unseenIds = (notifications ?? [])
    .filter((notification) => notification.seen_at === null)
    .map((notification) => notification.id)
  if (unseenIds.some((unseenId) => !fresh.has(unseenId))) {
    setFresh(new Set([...fresh, ...unseenIds]))
  }

  // Marks what it shows as seen, also what arrives while it's open.
  useEffect(() => {
    const ids = (notifications ?? [])
      .filter((notification) => notification.seen_at === null)
      .map((notification) => notification.id)
    if (ids.length === 0) return
    markSeen(ids).catch(() => {
      // They stay unseen and are tried again with the next load.
    })
  }, [notifications, markSeen])

  // The popover closes on a click outside it, and when the shell loses focus (e.g. to a frame).
  useEffect(() => {
    if (sheet) return
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null
      if (dialogRef.current?.contains(target) || bell.current?.contains(target)) return
      latestOnClose.current(false)
    }
    const onBlur = () => latestOnClose.current(false)
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      event.preventDefault()
      latestOnClose.current(true)
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    window.addEventListener('blur', onBlur)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
      window.removeEventListener('blur', onBlur)
    }
  }, [sheet, bell])

  // Where focus goes once a clear is done, as its button is gone or disabled then: the × of the
  // item now at `index` (the next one, or else the one before), or the panel itself. `id` is the
  // one being cleared (null for all): it's done when that's gone from the list.
  const focusAfterClear = useRef<{ id: number | null; index: number } | null>(null)

  useEffect(() => {
    const pending = focusAfterClear.current
    const dialog = dialogRef.current
    if (!pending || !dialog) return
    const list = notifications ?? []
    const done =
      pending.id === null
        ? list.length === 0
        : !list.some((notification) => notification.id === pending.id)
    if (!done) return
    focusAfterClear.current = null
    // A button just disabled ("Clear all") still has focus here, until the browser drops it.
    const active = document.activeElement
    if (active && active !== document.body && dialog.contains(active) && !active.matches(':disabled')) {
      return
    }
    const buttons = dialog.querySelectorAll<HTMLButtonElement>('[data-notif-clear]')
    ;(buttons[Math.min(pending.index, buttons.length - 1)] ?? dialog).focus()
  }, [notifications])

  /** Clears one (`id`, at `index` in the list) or all (`id` null). */
  const clear = (id: number | null, index: number) => {
    setActionError(null)
    focusAfterClear.current = { id, index }
    ;(id === null ? clearAll() : remove(id)).catch((err: unknown) => {
      focusAfterClear.current = null
      setActionError(message(err))
    })
  }

  // Closing the sheet by a tap: a double tap would land its second tap on what's beneath it.
  const closeByTap = (returnFocus: boolean) => {
    if (sheet) swallowClicks(350)
    onClose(returnFocus)
  }

  const open = (path: string) => {
    closeByTap(false)
    navigate(path)
  }

  const goToSettings = (event: MouseEvent<HTMLAnchorElement>) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    event.preventDefault()
    open('/settings/notifications')
  }

  const list = notifications ?? []
  const shownError = actionError ?? error

  return (
    <dialog
      ref={dialogRef}
      id={id}
      className={cx('notif-panel', sheet ? 'notif-panel--sheet' : 'notif-panel--popover')}
      aria-labelledby={titleId}
      tabIndex={-1}
      onCancel={(event) => {
        // Escape (or Android's back) on the modal sheet: closed through state, like the popover.
        event.preventDefault()
        onClose(true)
      }}
    >
      <div className="notif-panel-inner">
        <div className="notif-panel-header">
          <h2 id={titleId} className="notif-panel-title">
            Notifications
          </h2>
          <LinkButton disabled={list.length === 0} onClick={() => clear(null, 0)}>
            Clear all
          </LinkButton>
          {sheet && (
            <IconButton
              variant="ghost"
              label="Close notifications"
              icon={<X />}
              onClick={() => closeByTap(true)}
            />
          )}
        </div>
        {shownError && (
          <p className="notif-panel-error" role="alert">
            {shownError}
          </p>
        )}
        {notifications === null ? (
          !error && (
            <div className="notif-panel-loading">
              <span className="bx-spinner" aria-label="Loading notifications" />
            </div>
          )
        ) : list.length === 0 ? (
          <div className="notif-empty">
            <BellOff aria-hidden />
            <span className="notif-empty-title">No notifications</span>
            <span className="notif-empty-description">They're kept for 3 days.</span>
          </div>
        ) : (
          <ul className="notif-list" aria-label="Notifications">
            {list.map((notification, index) => (
              <NotificationItem
                key={notification.id}
                notification={notification}
                unseen={notification.seen_at === null || fresh.has(notification.id)}
                onOpen={open}
                onRemove={() => clear(notification.id, index)}
              />
            ))}
          </ul>
        )}
        <div className="notif-panel-footer">
          <a className="bx-link-button" href="/settings/notifications" onClick={goToSettings}>
            Push notifications on this device
          </a>
        </div>
      </div>
    </dialog>
  )
}

function NotificationItem({
  notification,
  unseen,
  onOpen,
  onRemove,
}: {
  notification: Notification
  unseen: boolean
  onOpen: (path: string) => void
  onRemove: () => void
}) {
  const { title, body, created_at: createdAt } = notification
  const link = notificationLink(notification.url)
  const bodyRef = useRef<HTMLSpanElement>(null)
  const [expanded, setExpanded] = useState(false)
  // Whether the clamped body hides some of it, so it needs "More".
  const [overflows, setOverflows] = useState(false)
  const bodyId = useId()

  useEffect(() => {
    const element = bodyRef.current
    if (!element || expanded) return
    const measure = () => setOverflows(element.scrollHeight > element.clientHeight + 1)
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    return () => observer.disconnect()
  }, [body, expanded])

  const content = (
    <>
      {unseen && <span className="bx-visually-hidden">Unseen: </span>}
      <span className="notif-title">{title}</span>
      {body && (
        <span
          ref={bodyRef}
          id={bodyId}
          className={cx('notif-body', !expanded && 'notif-body--clamped')}
        >
          {body}
        </span>
      )}
    </>
  )

  const onClick = (event: MouseEvent<HTMLAnchorElement>) => {
    // A new tab or window, as for any link.
    if (link?.kind !== 'app' || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return
    }
    event.preventDefault()
    onOpen(link.path)
  }

  return (
    <li className={cx('notif-item', unseen && 'notif-item--unseen')}>
      <span className="notif-dot" aria-hidden />
      <div className="notif-content">
        {link ? (
          <a
            className="notif-main notif-main--link"
            href={link.kind === 'app' ? link.path : link.href}
            target={link.kind === 'external' ? '_blank' : undefined}
            rel={link.kind === 'external' ? 'noopener noreferrer' : undefined}
            onClick={onClick}
          >
            {content}
          </a>
        ) : (
          <div className="notif-main">{content}</div>
        )}
        <div className="notif-meta">
          <time dateTime={createdAt} title={new Date(createdAt).toLocaleString()}>
            {formatTimeAgo(createdAt)}
          </time>
          {body && (overflows || expanded) && (
            <LinkButton
              aria-expanded={expanded}
              aria-controls={bodyId}
              onClick={() => setExpanded(!expanded)}
            >
              {expanded ? 'Less' : 'More'}
            </LinkButton>
          )}
        </div>
      </div>
      <IconButton
        variant="ghost"
        size="sm"
        label={`Clear “${title}”`}
        icon={<X />}
        data-notif-clear=""
        onClick={onRemove}
      />
    </li>
  )
}
