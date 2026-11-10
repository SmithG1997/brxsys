import { Banner, Button, EmptyState, Nav, NavItem, PageHeader } from '@brxsys/ui-kit'
import { ArrowLeft, Box } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState } from 'react'
import { ApiError } from '../api'
import { useAuth } from '../auth/AuthContext'
import type { Package } from '../packages'
import { navigate } from '../router'
import { PACKAGE_SECTIONS, packageSectionPath, type PackageSectionId } from './settings/package/sections'

/** How often the package refreshes, so its status stays current. */
const REFRESH_MS = 5000

/** One package's settings, with a menu of its own in place of the settings sections. */
export function PackageSettingsPage({ name, section }: { name: string; section: PackageSectionId }) {
  const { authFetch } = useAuth()
  const [pkg, setPkg] = useState<Package | null>(null)
  const [missing, setMissing] = useState(false)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [reloads, setReloads] = useState(0)
  const reload = useCallback(() => setReloads((count) => count + 1), [])
  const current = PACKAGE_SECTIONS.find(({ id }) => id === section) ?? PACKAGE_SECTIONS[0]

  useEffect(() => {
    let cancelled = false
    const fetchPackage = async () => {
      try {
        const next = await authFetch<Package>(`/api/packages/${encodeURIComponent(name)}`)
        if (cancelled) return
        setPkg(next)
        setMissing(false)
        setLoadError(null)
      } catch (err) {
        if (cancelled) return
        if (err instanceof ApiError && err.status === 404) setMissing(true)
        else setLoadError(err instanceof Error ? err.message : String(err))
      }
    }
    void fetchPackage()
    const timer = window.setInterval(() => void fetchPackage(), REFRESH_MS)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [authFetch, name, reloads])

  const back = () => navigate('/settings/packages')

  return (
    <>
      <PageHeader title="Settings" />
      <div className="settings-layout">
        <div className="settings-nav package-menu">
          <Button variant="ghost" size="sm" icon={<ArrowLeft />} onClick={back}>
            Packages
          </Button>
          <div className="package-menu-identity">
            {pkg ? (
              <img className="package-icon" src={pkg.icon_url} alt="" width={36} height={36} />
            ) : (
              <span className="package-icon package-icon--empty" />
            )}
            <div className="package-menu-name">
              <strong>{name}</strong>
              {pkg && <span>{pkg.version}</span>}
            </div>
          </div>
          <Nav orientation="vertical" aria-label={`${name} settings`}>
            {PACKAGE_SECTIONS.map(({ id, label, Icon }) => (
              <NavItem
                key={id}
                icon={<Icon />}
                active={id === current.id}
                disabled={missing}
                onClick={() => navigate(packageSectionPath(name, id))}
              >
                {label}
              </NavItem>
            ))}
          </Nav>
        </div>

        <div className="settings-content">
          {loadError && <Banner title="Couldn't load the package">{loadError}</Banner>}
          {missing && (
            <EmptyState
              icon={<Box />}
              title={`${name} isn't installed`}
              action={<Button onClick={back}>Back to packages</Button>}
            />
          )}
          {!pkg && !missing && !loadError && (
            <div className="settings-loading">
              <span className="bx-spinner" aria-label="Loading" />
            </div>
          )}
          {pkg && !missing && <current.Component pkg={pkg} reload={reload} />}
        </div>
      </div>
    </>
  )
}
