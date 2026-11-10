import { useAuth } from './auth/AuthContext'
import { AppShell } from './components/AppShell'
import { Redirect } from './components/Redirect'
import { PagesProvider } from './package-pages/PagesProvider'
import { HomePage } from './pages/HomePage'
import { LoginPage } from './pages/LoginPage'
import { NotFoundPage } from './pages/NotFoundPage'
import { PackagePage } from './pages/PackagePage'
import { PackageSettingsPage } from './pages/PackageSettingsPage'
import { SettingsPage } from './pages/SettingsPage'
import { PACKAGE_SECTIONS, type PackageSectionId } from './pages/settings/package/sections'
import { SETTINGS_SECTIONS } from './pages/settings/sections'
import { usePath } from './router'

/** The id in /pages/<id>. */
function packagePageId(path: string): number | null {
  const match = /^\/pages\/(\d+)\/?$/.exec(path)
  return match ? Number(match[1]) : null
}

/** The package and section in /settings/packages/<name>[/<section>]. */
function packageSettings(path: string): { name: string; section: PackageSectionId } | null {
  const match = /^\/settings\/packages\/([^/]+)(?:\/([^/]+))?\/?$/.exec(path)
  if (!match) return null
  const section = PACKAGE_SECTIONS.find(({ id }) => id === (match[2] ?? PACKAGE_SECTIONS[0].id))
  return section ? { name: decodeURIComponent(match[1]), section: section.id } : null
}

function Page({ path }: { path: string }) {
  if (path === '/') return <HomePage />
  if (path === '/settings' || path === '/settings/') {
    return <Redirect to={`/settings/${SETTINGS_SECTIONS[0].id}`} />
  }
  const section = SETTINGS_SECTIONS.find((section) => path === `/settings/${section.id}`)
  if (section) return <SettingsPage section={section.id} />
  const pkg = packageSettings(path)
  // Keyed by name, so another package's page starts fresh instead of showing this one's data.
  if (pkg) return <PackageSettingsPage key={pkg.name} name={pkg.name} section={pkg.section} />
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
    case 'authenticated': {
      const pageId = packagePageId(path)
      return (
        <PagesProvider>
          {pageId === null ? (
            <AppShell>
              <Page path={path} />
            </AppShell>
          ) : (
            <AppShell fullBleed>
              <PackagePage id={pageId} />
            </AppShell>
          )}
        </PagesProvider>
      )
    }
  }
}

export default App
