import { Avatar, Brand, Container, IconButton, Nav, NavItem, cx, useTheme } from '@brxsys/ui-kit'
import { LogOut, Moon, Settings, Sun } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, type ReactNode } from 'react'
import { useAuth } from '../auth/AuthContext'
import { NotificationBell } from '../notifications/NotificationBell'
import { usePages, type Page } from '../package-pages/PagesContext'
import { registeredPageRoute } from '../package-pages/routes'
import { navigate, usePath } from '../router'
import { useMediaQuery } from '../useMediaQuery'
import { CompactTopBar } from './CompactTopBar'

/** The ui-kit's phone breakpoint: below it the top bar is compact, with the rest in a menu. */
const PHONE = '(width < 640px)'

/** The pinned page the current path is in: the one with the longest route it's at or under. */
function activePage(pinned: Page[], path: string): Page | undefined {
  const within = (route: string) => {
    const base = route.replace(/\/$/, '')
    return path === base || path.startsWith(`${base}/`)
  }
  return pinned
    .filter((page) => within(registeredPageRoute(page)))
    .sort((a, b) => registeredPageRoute(b).length - registeredPageRoute(a).length)[0]
}

/**
 * Scrolls the sideways-scrolling `nav` just enough to show all of `item`. Rounded up to whole
 * pixels: WebKit drops the fraction of `scrollLeft`, which would leave the item a pixel short.
 */
function reveal(nav: HTMLElement, item: Element) {
  const navBox = nav.getBoundingClientRect()
  const itemBox = item.getBoundingClientRect()
  if (itemBox.left < navBox.left) nav.scrollLeft -= Math.ceil(navBox.left - itemBox.left)
  else if (itemBox.right > navBox.right) nav.scrollLeft += Math.ceil(itemBox.right - navBox.right)
}

/**
 * The top bar and page frame around every signed-in page. `fullBleed` gives the content all of
 * the viewport below the top bar, e.g. for a package page's iframe. `fill` keeps the page's margins
 * but makes it exactly as tall as the viewport below the top bar, so content can stretch to the
 * bottom, e.g. a package's settings iframe.
 */
export function AppShell({
  fullBleed = false,
  fill = false,
  children,
}: {
  fullBleed?: boolean
  fill?: boolean
  children: ReactNode
}) {
  const { user, logout } = useAuth()
  const { pages } = usePages()
  const [theme, setTheme] = useTheme()
  const path = usePath()
  const inSettings = path.startsWith('/settings')
  const pinned = pages?.filter((page) => page.pinned) ?? []
  const active = activePage(pinned, path)
  const phone = useMediaQuery(PHONE)
  const navRef = useRef<HTMLElement>(null)

  // The nav scrolls sideways when the pages don't fit: keep the active one in view, also when the
  // nav's width changes (a resize or a tablet's rotation).
  useEffect(() => {
    const nav = navRef.current
    if (!nav) return
    const revealActive = () => {
      const item = nav.querySelector('[aria-current="page"]')
      if (item) reveal(nav, item)
    }
    revealActive()
    const observer = new ResizeObserver(revealActive)
    observer.observe(nav)
    return () => observer.disconnect()
  }, [active, phone, pinned.length])

  return (
    <div className={cx('shell', (fullBleed || fill) && 'shell--full')}>
      {phone ? (
        <CompactTopBar pinned={pinned} active={active} inSettings={inSettings} />
      ) : (
        <Container className="topbar">
          <Brand>brxsys</Brand>
          <Nav
            ref={navRef}
            aria-label="Pages"
            className="topbar-nav"
            // Not every browser scrolls a partly hidden item into view when Tab focuses it.
            onFocus={(event) => reveal(event.currentTarget, event.target)}
          >
            {pinned.map((page) => (
              <NavItem
                key={page.id}
                active={page === active}
                onClick={() => navigate(registeredPageRoute(page))}
              >
                {page.title}
              </NavItem>
            ))}
          </Nav>
          <div className="topbar-end">
            <NotificationBell />
            <IconButton
              variant="ghost"
              label={theme === 'dark' ? 'Light theme' : 'Dark theme'}
              icon={theme === 'dark' ? <Sun /> : <Moon />}
              onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
            />
            <IconButton
              variant={inSettings ? 'default' : 'ghost'}
              label="Settings"
              icon={<Settings />}
              aria-current={inSettings ? 'page' : undefined}
              onClick={() => navigate('/settings')}
            />
            <IconButton variant="ghost" label="Sign out" icon={<LogOut />} onClick={logout} />
            <Avatar name={user?.username ?? ''} shape="circle" size={32} tone="accent" />
          </div>
        </Container>
      )}
      {fullBleed ? children : <Container className={cx('page', fill && 'page--fill')}>{children}</Container>}
    </div>
  )
}
