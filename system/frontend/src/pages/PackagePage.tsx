import { PackageFrame } from '../components/PackageFrame'
import { frameUrl, pageRoute, parseFrameUrl } from '../package-pages/routes'
import { navigate } from '../router'

/** A URL inside a package, in an iframe filling everything below the top bar. The shell's URL
 * follows the frame as it navigates. */
export function PackagePage({ pkg, path }: { pkg: string; path: string }) {
  return (
    <PackageFrame
      className="package-frame"
      pkg={pkg}
      src={frameUrl(pkg, path)}
      title={pkg}
      onNavigate={(url) => {
        // Also into another package, which then opens in a frame of its own.
        const shown = parseFrameUrl(url)
        if (shown) navigate(pageRoute(shown.pkg, shown.path), { replace: true })
      }}
    />
  )
}
