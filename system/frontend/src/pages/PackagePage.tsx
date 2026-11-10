import { useEffect, useState } from 'react'
import { useAuth } from '../auth/AuthContext'
import { PackageFrame } from '../components/PackageFrame'
import type { Page } from '../package-pages/PagesContext'
import { frameUrl, pageRoute, parseFrameUrl } from '../package-pages/routes'
import { navigate } from '../router'
import { packageSettingsPath, settingsPageRest } from './settings/package/sections'

/** A URL inside a package, in an iframe filling everything below the top bar. The shell's URL
 * follows the frame as it navigates. */
export function PackagePage({ pkg, path }: { pkg: string; path: string }) {
  const { authFetch } = useAuth()
  const [settingsPages, setSettingsPages] = useState<Page[]>([])

  useEffect(() => {
    let cancelled = false
    authFetch<Page[]>(`/api/pages?kind=settings&package=${encodeURIComponent(pkg)}`).then(
      (pages) => !cancelled && setSettingsPages(pages),
      // Without them, its settings pages just open as pages.
      () => {},
    )
    return () => {
      cancelled = true
    }
  }, [authFetch, pkg])

  return (
    <PackageFrame
      className="package-frame"
      pkg={pkg}
      src={frameUrl(pkg, path)}
      title={pkg}
      onNavigate={(url) => {
        const shown = parseFrameUrl(url)
        if (!shown) return
        // Into one of its settings pages: show it in the package's settings.
        for (const page of shown.pkg === pkg ? settingsPages : []) {
          const rest = settingsPageRest(page.path, shown.path)
          if (page.name && rest !== null) {
            navigate(packageSettingsPath(pkg, { page: page.name, rest }))
            return
          }
        }
        // Also into another package, which then opens in a frame of its own.
        navigate(pageRoute(shown.pkg, shown.path), { replace: true })
      }}
    />
  )
}
