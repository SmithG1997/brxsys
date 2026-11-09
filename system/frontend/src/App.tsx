import { useEffect } from 'react'
import { useAuth } from './auth/AuthContext'
import { AppShell } from './components/AppShell'
import { HomePage } from './pages/HomePage'
import { LoginPage } from './pages/LoginPage'
import { NotFoundPage } from './pages/NotFoundPage'
import { SettingsPage } from './pages/SettingsPage'
import { SETTINGS_SECTIONS } from './pages/settings/sections'
import { navigate, usePath } from './router'

function Redirect({ to }: { to: string }) {
  useEffect(() => navigate(to, { replace: true }), [to])
  return null
}

function Page({ path }: { path: string }) {
  if (path === '/') return <HomePage />
  if (path === '/settings' || path === '/settings/') {
    return <Redirect to={`/settings/${SETTINGS_SECTIONS[0].id}`} />
  }
  const section = SETTINGS_SECTIONS.find((section) => path === `/settings/${section.id}`)
  if (section) return <SettingsPage section={section.id} />
  return <NotFoundPage />
}

function App() {
  const { status } = useAuth()
  const path = usePath()

  switch (status) {
    case 'loading':
      return (
        <main className="app-center" aria-busy>
          <span className="bx-spinner" aria-label="Loading" />
        </main>
      )
    case 'anonymous':
      return <LoginPage />
    case 'authenticated':
      return (
        <AppShell>
          <Page path={path} />
        </AppShell>
      )
  }
}

export default App
