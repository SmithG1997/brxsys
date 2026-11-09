import { Avatar, Brand, Container, IconButton, Nav, NavItem, useTheme } from '@brxsys/ui-kit'
import { Moon, Settings, Sun } from '@brxsys/ui-kit/icons'
import type { ReactNode } from 'react'
import { useAuth } from '../auth/AuthContext'
import { navigate, usePath } from '../router'

/** The top bar and page frame around every signed-in page. */
export function AppShell({ children }: { children: ReactNode }) {
  const { user } = useAuth()
  const [theme, setTheme] = useTheme()
  const path = usePath()
  const inSettings = path.startsWith('/settings')

  return (
    <>
      <Container className="topbar">
        <Brand>brxsys</Brand>
        <Nav>
          <NavItem active={path === '/'} onClick={() => navigate('/')}>
            Dashboard
          </NavItem>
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
          <Avatar name={user?.username ?? ''} shape="circle" size={32} tone="accent" />
        </div>
      </Container>
      <Container className="page">{children}</Container>
    </>
  )
}
