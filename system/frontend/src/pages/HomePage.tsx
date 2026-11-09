import { Avatar, Brand, Button, Container, IconButton, Nav, NavItem, PageHeader, useTheme } from '@brxsys/ui-kit'
import { LogOut, Moon, Sun } from '@brxsys/ui-kit/icons'
import { useAuth } from '../auth/AuthContext'

function greeting(date = new Date()) {
  const hour = date.getHours()
  if (hour < 12) return 'Good morning'
  if (hour < 18) return 'Good afternoon'
  return 'Good evening'
}

export function HomePage() {
  const { user, logout } = useAuth()
  const [theme, setTheme] = useTheme()
  const username = user?.username ?? ''

  return (
    <>
      <Container className="topbar">
        <Brand>brxsys</Brand>
        <Nav>
          <NavItem active>Dashboard</NavItem>
        </Nav>
        <div className="topbar-end">
          <IconButton
            variant="ghost"
            label={theme === 'dark' ? 'Light theme' : 'Dark theme'}
            icon={theme === 'dark' ? <Sun /> : <Moon />}
            onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
          />
          <Avatar name={username} shape="circle" size={32} tone="accent" />
        </div>
      </Container>
      <Container className="page">
        <PageHeader
          title={`${greeting()}, ${username}`}
          description="Packages and settings will show up here."
          actions={
            <Button icon={<LogOut />} onClick={logout}>
              Sign out
            </Button>
          }
        />
      </Container>
    </>
  )
}
