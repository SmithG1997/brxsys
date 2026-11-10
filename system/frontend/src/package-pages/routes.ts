import type { Page } from './PagesContext'

// Package pages open in the shell at /pages/<package><path>, showing /pkg/<package><path> in an
// iframe. Any URL of a package can be opened this way: registering a page only lists it.

const PAGES = '/pages/'
const PKG = '/pkg/'

/** A path inside a package, as it goes after /pkg/<package>: `/`, or the rest of the URL. */
function inside(rest: string) {
  return rest === '' ? '/' : rest
}

/** The shell's route for a URL inside a package. */
export function pageRoute(pkg: string, path: string) {
  return `${PAGES}${pkg}${inside(path)}`
}

/** The shell's route for a registered page. */
export function registeredPageRoute(page: Page) {
  return pageRoute(page.package, page.path)
}

/** Splits `<prefix><package><rest>` into the package and the URL inside it. */
function split(url: string, prefix: string): { pkg: string; path: string } | null {
  if (!url.startsWith(prefix)) return null
  const match = /^([^/?#]+)(.*)$/.exec(url.slice(prefix.length))
  if (!match) return null
  const [, pkg, rest] = match
  // `/pages/x?a` is `/pkg/x/?a`.
  return { pkg, path: rest.startsWith('/') ? rest : `/${rest}` }
}

/** The package and the URL inside it of a /pages route. */
export function parsePageRoute(url: string) {
  return split(url, PAGES)
}

/** Where the iframe goes for a URL inside a package. */
export function frameUrl(pkg: string, path: string) {
  return `${PKG}${pkg}${inside(path)}`
}

/** The package and the URL inside it that a frame shows, if it shows one. */
export function parseFrameUrl(url: string) {
  return split(url, PKG)
}
