import { Avatar, BrandMark, Container, IconButton, Nav, NavItem, useTheme } from '@brxsys/ui-kit'
import { LogOut, Menu, Moon, Settings, Sun, X } from '@brxsys/ui-kit/icons'
import { useEffect, useId, useRef, useState } from 'react'
import { useAuth } from '../auth/AuthContext'
import { NotificationBell } from '../notifications/NotificationBell'
import type { Page } from '../package-pages/PagesContext'
import { registeredPageRoute } from '../package-pages/routes'
import { navigate } from '../router'

/** Marks the history entry the menu pushes while it's open, so the back button closes it. */
const MENU_STATE = 'brxsysMenu'

/** How long after opening the menu its Close button ignores clicks, so a double tap on the Menu
 * button (whose spot the Close button takes) doesn't close the menu it just opened. */
const CLOSE_GUARD_MS = 400

function menuEntryOnTop(): boolean {
  const state: unknown = window.history.state
  return typeof state === 'object' && state !== null && MENU_STATE in state
}

// A reload keeps the entry's state, but the menu starts closed: step back off its entry, so the
// next back press leaves the page instead of landing on the same URL. Once per page load, also
// when the reload is at a width without the compact bar.
let loadBackPending = menuEntryOnTop()
if (loadBackPending) {
  window.addEventListener('popstate', () => (loadBackPending = false), { once: true })
  window.history.back()
}

/**
 * The phone top bar: the current page's title, the notification bell and a menu button. The menu
 * is a drawer with the pinned pages, Settings, the theme and Sign out. Built on a modal <dialog>,
 * so focus stays in it and Escape closes it; while it's open it has a history entry of its own, so
 * back closes it too.
 */
export function CompactTopBar({
  pinned,
  active,
  inSettings,
}: {
  pinned: Page[]
  active: Page | undefined
  inSettings: boolean
}) {
  const { user, logout } = useAuth()
  const [theme, setTheme] = useTheme()
  const [open, setOpen] = useState(false)
  const dialogRef = useRef<HTMLDialogElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  // Set while a history.back() we asked for hasn't arrived yet, so we never go back twice. The
  // module may have asked for one at load (see above).
  const backPending = useRef(loadBackPending)
  const openedAt = useRef(0)
  const menuId = useId()
  const username = user?.username ?? ''

  const leaveMenuEntry = () => {
    if (menuEntryOnTop() && !backPending.current) {
      backPending.current = true
      window.history.back()
    }
  }

  useEffect(() => {
    const onPopState = () => {
      backPending.current = false
      // Back from the menu's entry closes it; forward onto it opens it again.
      setOpen(menuEntryOnTop())
    }
    window.addEventListener('popstate', onPopState)
    return () => {
      window.removeEventListener('popstate', onPopState)
      // Gone with the menu open (a wider screen, signing out): take its entry back out.
      leaveMenuEntry()
    }
  }, [])

  useEffect(() => {
    const dialog = dialogRef.current
    if (!dialog) return
    if (open && !dialog.open) dialog.showModal()
    if (!open && dialog.open) {
      dialog.close()
      buttonRef.current?.focus()
    }
  }, [open])

  const openMenu = () => {
    if (!menuEntryOnTop()) window.history.pushState({ [MENU_STATE]: true }, '')
    openedAt.current = performance.now()
    setOpen(true)
  }

  const closeMenu = () => {
    leaveMenuEntry()
    setOpen(false)
  }

  /** Goes to `route` from the menu: the page replaces the menu's history entry. */
  const go = (route: string) => {
    setOpen(false)
    if (!menuEntryOnTop() || backPending.current) navigate(route)
    else if (route === window.location.pathname + window.location.search + window.location.hash) {
      // Already there: navigate() wouldn't replace the menu's entry.
      leaveMenuEntry()
    }
    else navigate(route, { replace: true })
  }

  const title = active?.title ?? (inSettings ? 'Settings' : 'brxsys')

  return (
    <Container className="topbar topbar--compact">
      <BrandMark size={28} />
      <span className="topbar-title">{title}</span>
      <NotificationBell sheet />
      <IconButton
        ref={buttonRef}
        variant="ghost"
        label="Menu"
        icon={<Menu />}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={menuId}
        onClick={openMenu}
      />
      <dialog
        ref={dialogRef}
        id={menuId}
        className="system-menu"
        aria-label="Menu"
        onCancel={(event) => {
          // Keep `open` in state: Escape (or Android's back) closes it through closeMenu.
          event.preventDefault()
          closeMenu()
        }}
        onClick={(event) => {
          // The inner wrapper covers the whole drawer, so a click on the <dialog> itself is on the backdrop.
          if (event.target === event.currentTarget) closeMenu()
        }}
        onKeyDown={(event) => {
          // A modal dialog keeps focus off the page, but Tab past its end goes to the browser's
          // own controls: wrap around instead, so focus stays in the menu.
          if (event.key !== 'Tab') return
          const buttons = event.currentTarget.querySelectorAll('button')
          const first = buttons[0]
          const last = buttons[buttons.length - 1]
          if (event.shiftKey && document.activeElement === first) {
            event.preventDefault()
            last.focus()
          } else if (!event.shiftKey && document.activeElement === last) {
            event.preventDefault()
            first.focus()
          }
        }}
      >
        <div className="system-menu-inner">
          <div className="system-menu-user">
            <Avatar name={username} shape="circle" size={36} tone="accent" />
            <span className="system-menu-username">{username}</span>
            <IconButton
              variant="ghost"
              label="Close menu"
              icon={<X />}
              onClick={() => {
                if (performance.now() - openedAt.current >= CLOSE_GUARD_MS) closeMenu()
              }}
            />
          </div>
          {pinned.length > 0 && (
            <Nav orientation="vertical" aria-label="Pages" className="system-menu-list">
              {pinned.map((page) => (
                <NavItem
                  key={page.id}
                  active={page === active}
                  onClick={() => go(registeredPageRoute(page))}
                >
                  <span className="system-menu-label">{page.title}</span>
                </NavItem>
              ))}
            </Nav>
          )}
          <hr className="system-menu-divider" />
          <div className="bx-nav bx-nav--vertical system-menu-list">
            <NavItem icon={<Settings />} active={inSettings} onClick={() => go('/settings')}>
              Settings
            </NavItem>
            <NavItem
              icon={theme === 'dark' ? <Sun /> : <Moon />}
              onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
            >
              {theme === 'dark' ? 'Light theme' : 'Dark theme'}
            </NavItem>
            <NavItem icon={<LogOut />} onClick={logout}>
              Sign out
            </NavItem>
          </div>
        </div>
      </dialog>
    </Container>
  )
}
