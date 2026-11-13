import { Banner, Button, EmptyState, Nav, NavItem, PageHeader } from '@brxsys/ui-kit'
import { ArrowLeft, Box, PanelsTopLeft, Settings2 } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState } from 'react'
import { ApiError } from '../api'
import { useAuth } from '../auth/AuthContext'
import { PackageFrame } from '../components/PackageFrame'
import { Redirect } from '../components/Redirect'
import type { Page } from '../package-pages/PagesContext'
import { frameUrl, pageRoute, parseFrameUrl } from '../package-pages/routes'
import type { Package } from '../packages'
import { navigate } from '../router'
import { useScrollActiveIntoView } from '../useScrollActiveIntoView'
import {
  PACKAGE_SECTIONS,
  packageSettingsPath,
  settingsPagePath,
  settingsPageRest,
  type PackageSettingsView,
} from './settings/package/sections'

/** How often the package refreshes, so its status and settings pages stay current. */
const REFRESH_MS = 5000

/** What the name stands for: an installed package or a dev tunnel. A tunnel has none of the
 * system's sections, only its settings pages. */
type Target = Package | 'missing'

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
        return await authFetch<Package>(`/api/packages/${encoded}`)
      } catch (err) {
        if (err instanceof ApiError && err.status === 404) return 'missing'
        throw err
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
  const go = (next: PackageSettingsView, options?: { replace?: boolean }) =>
    navigate(packageSettingsPath(name, next), options)
  const found = target && target !== 'missing' ? target : null
  const tunnel = found?.kind === 'tunnel' ? found : null
  const pkg = found?.kind === 'package' ? found : null
  const section = 'section' in view ? PACKAGE_SECTIONS.find(({ id }) => id === view.section) : null
  const settingsPage =
    'page' in view ? settingsPages?.find((page) => page.name === view.page) : null
  // Its items show up once the package and its pages are loaded.
  const nav = useRef<HTMLElement>(null)
  useScrollActiveIntoView(
    nav,
    `${'page' in view ? view.page : view.section} ${found?.kind} ${settingsPages?.length}`,
  )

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
    if (settingsPage && 'page' in view) {
      return (
        <PackageFrame
          key={settingsPage.id}
          className="settings-frame"
          pkg={name}
          src={frameUrl(name, settingsPagePath(settingsPage.path, view.rest))}
          title={settingsPage.title}
          onNavigate={(url) => {
            const shown = parseFrameUrl(url)
            if (!shown) return
            const rest =
              shown.pkg === name ? settingsPageRest(settingsPage.path, shown.path) : null
            if (rest !== null) {
              go({ page: view.page, rest }, { replace: true })
            } else {
              // It left its settings page: show where it went as a page.
              navigate(pageRoute(shown.pkg, shown.path))
            }
          }}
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
      return (
        <Redirect to={packageSettingsPath(name, { page: settingsPages[0].name!, rest: '' })} />
      )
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
            onClick={() => navigate('/settings/packages')}
          >
            Packages
          </Button>
          <div className="package-menu-identity">
            {found && (
              <img className="package-icon" src={found.icon_url} alt="" width={36} height={36} />
            )}
            {!found && <span className="package-icon package-icon--empty" />}
            <div className="package-menu-name">
              <strong title={name}>{name}</strong>
              {pkg && <span>{pkg.version}</span>}
              {tunnel && <span>{tunnel.version} · dev tunnel</span>}
            </div>
          </div>
          <Nav
            ref={nav}
            orientation="vertical"
            aria-label={`${name} settings`}
            className="settings-tabs"
          >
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
                    active={'page' in view && view.page === page.name}
                    onClick={() => go({ page: page.name!, rest: '' })}
                    title={page.title}
                  >
                    <span className="settings-tab-label">{page.title}</span>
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
