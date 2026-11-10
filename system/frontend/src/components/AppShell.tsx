import { Avatar, Brand, Container, IconButton, Nav, NavItem, cx, useTheme } from '@brxsys/ui-kit'
import { LogOut, Moon, Settings, Sun } from '@brxsys/ui-kit/icons'
import type { ReactNode } from 'react'
import { useAuth } from '../auth/AuthContext'
import { usePages } from '../package-pages/PagesContext'
import { navigate, usePath } from '../router'

/**
 * The top bar and page frame around every signed-in page. `fullBleed` gives the content all of
 * the viewport below the top bar, e.g. for a package page's iframe.
 */
export function AppShell({ fullBleed = false, children }: { fullBleed?: boolean; children: ReactNode }) {
  const { user, logout } = useAuth()
  const { pages } = usePages()
  const [theme, setTheme] = useTheme()
  const path = usePath()
  const inSettings = path.startsWith('/settings')
  const pinned = pages?.filter((page) => page.pinned) ?? []

  return (
    <div className={cx('shell', fullBleed && 'shell--full')}>
      <Container className="topbar">
        <Brand>brxsys</Brand>
        <Nav>
          {pinned.map((page) => (
            <NavItem
              key={page.id}
              active={path === `/pages/${page.id}`}
              onClick={() => navigate(`/pages/${page.id}`)}
            >
              {page.title}
            </NavItem>
          ))}
        </Nav>
        <div className="topbar-end">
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
      {fullBleed ? children : <Container className="page">{children}</Container>}
    </div>
  )
}
