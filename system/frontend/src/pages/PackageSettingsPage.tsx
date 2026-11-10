import { Avatar, Banner, Button, EmptyState, Nav, NavItem, PageHeader } from '@brxsys/ui-kit'
import { ArrowLeft, Box, PanelsTopLeft, Settings2 } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState } from 'react'
import { ApiError } from '../api'
import { useAuth } from '../auth/AuthContext'
import { PackageFrame } from '../components/PackageFrame'
import { Redirect } from '../components/Redirect'
import type { Page } from '../package-pages/PagesContext'
import type { Package } from '../packages'
import { navigate } from '../router'
import type { DevTunnel } from './settings/DevTunnelsSection'
import {
  PACKAGE_SECTIONS,
  packageSettingsPath,
  type PackageSettingsView,
} from './settings/package/sections'

/** How often the package refreshes, so its status and settings pages stay current. */
const REFRESH_MS = 5000

/** What the name stands for: an installed package, or a dev tunnel, which has no package record,
 * so only its settings pages. */
type Target = { pkg: Package } | { tunnel: DevTunnel } | 'missing'

/**
 * One package's settings, with a menu of its own in place of the settings sections: the system's
 * sections, then the settings pages the package registered, shown in its iframe.
 */
export function PackageSettingsPage({ name, view }: { name: string; view: PackageSettingsView }) {
  const { authFetch } = useAuth()
  const [target, setTarget] = useState<Target | null>(null)
  const [settingsPages, setSettingsPages] = useState<Page[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [reloads, setReloads] = useState(0)
  const reload = useCallback(() => setReloads((count) => count + 1), [])

  useEffect(() => {
    let cancelled = false
    const encoded = encodeURIComponent(name)
    const findTarget = async (): Promise<Target> => {
      try {
        return { pkg: await authFetch<Package>(`/api/packages/${encoded}`) }
      } catch (err) {
        if (!(err instanceof ApiError && err.status === 404)) throw err
        const tunnels = await authFetch<DevTunnel[]>('/api/tunnels')
        const tunnel = tunnels.find((tunnel) => tunnel.name === name)
        return tunnel ? { tunnel } : 'missing'
      }
    }
    const fetchAll = async () => {
      try {
        const [next, pages] = await Promise.all([
          findTarget(),
          authFetch<Page[]>(`/api/pages?kind=settings&package=${encoded}`),
        ])
        if (cancelled) return
        setTarget(next)
        setSettingsPages(pages)
        setLoadError(null)
      } catch (err) {
        if (!cancelled) setLoadError(err instanceof Error ? err.message : String(err))
      }
    }
    void fetchAll()
    const timer = window.setInterval(() => void fetchAll(), REFRESH_MS)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [authFetch, name, reloads])

  const back = () => navigate('/settings/packages')
  const go = (next: PackageSettingsView) => navigate(packageSettingsPath(name, next))
  const pkg = target && target !== 'missing' && 'pkg' in target ? target.pkg : null
  const tunnel = target && target !== 'missing' && 'tunnel' in target ? target.tunnel : null
  const section = 'section' in view ? PACKAGE_SECTIONS.find(({ id }) => id === view.section) : null
  const settingsPage = 'page' in view ? settingsPages?.find(({ id }) => id === view.page) : null

  const content = () => {
    if (loadError && !target) return null
    if (target === null || settingsPages === null) {
      return (
        <div className="settings-loading">
          <span className="bx-spinner" aria-label="Loading" />
        </div>
      )
    }
    if (target === 'missing') {
      return (
        <EmptyState
          icon={<Box />}
          title={`${name} isn't installed`}
          action={<Button onClick={back}>Back to packages</Button>}
        />
      )
    }
    if (settingsPage) {
      return (
        <PackageFrame
          key={settingsPage.id}
          className="settings-frame"
          pkg={settingsPage.package}
          url={settingsPage.url}
          title={settingsPage.title}
        />
      )
    }
    if ('page' in view) {
      return (
        <EmptyState
          icon={<PanelsTopLeft />}
          title="This page isn't there anymore"
          action={<Button onClick={() => go({ section: 'general' })}>Back</Button>}
        />
      )
    }
    if (pkg && section) return <section.Component pkg={pkg} reload={reload} />
    // A dev tunnel has none of the system's sections: open its first settings page.
    if (settingsPages.length > 0) {
      return <Redirect to={packageSettingsPath(name, { page: settingsPages[0].id })} />
    }
    return <EmptyState icon={<Settings2 />} title={`${name} has no settings`} />
  }

  return (
    <>
      <PageHeader title="Settings" />
      <div className="settings-layout">
        <div className="settings-nav package-menu">
          <Button
            variant="ghost"
            size="sm"
            icon={<ArrowLeft />}
            onClick={() => navigate(tunnel ? '/settings/dev-tunnels' : '/settings/packages')}
          >
            {tunnel ? 'Dev tunnels' : 'Packages'}
          </Button>
          <div className="package-menu-identity">
            {pkg && (
              <img className="package-icon" src={pkg.icon_url} alt="" width={36} height={36} />
            )}
            {tunnel && <Avatar name={name} size={36} />}
            {!pkg && !tunnel && <span className="package-icon package-icon--empty" />}
            <div className="package-menu-name">
              <strong>{name}</strong>
              {pkg && <span>{pkg.version}</span>}
              {tunnel && <span>{tunnel.version} · dev tunnel</span>}
            </div>
          </div>
          <Nav orientation="vertical" aria-label={`${name} settings`}>
            {pkg &&
              PACKAGE_SECTIONS.map(({ id, label, Icon }) => (
                <NavItem
                  key={id}
                  icon={<Icon />}
                  active={section?.id === id}
                  onClick={() => go({ section: id })}
                >
                  {label}
                </NavItem>
              ))}
            {(pkg || tunnel) && settingsPages && settingsPages.length > 0 && (
              <>
                {pkg && <hr className="package-menu-divider" />}
                {settingsPages.map((page) => (
                  <NavItem
                    key={page.id}
                    icon={<Settings2 />}
                    active={'page' in view && view.page === page.id}
                    onClick={() => go({ page: page.id })}
                  >
                    {page.title}
                  </NavItem>
                ))}
              </>
            )}
          </Nav>
        </div>

        <div className="settings-content">
          {loadError && <Banner title="Couldn't load the package">{loadError}</Banner>}
          {content()}
        </div>
      </div>
    </>
  )
}
