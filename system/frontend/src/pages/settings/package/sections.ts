import { History, Info } from '@brxsys/ui-kit/icons'
import type { Package } from '../../../packages'
import { GeneralSection } from './GeneralSection'
import { SnapshotsSection } from './SnapshotsSection'

export type PackageSectionProps = {
  pkg: Package
  /** Loads the package again, e.g. after something changed its status or version. */
  reload: () => void
}

/** The system's sections of a package's settings, in menu order. */
export const PACKAGE_SECTIONS = [
  { id: 'general', label: 'General', Icon: Info, Component: GeneralSection },
  { id: 'snapshots', label: 'Snapshots', Icon: History, Component: SnapshotsSection },
] as const

export type PackageSectionId = (typeof PACKAGE_SECTIONS)[number]['id']

/** What a package's settings page shows: one of the system's sections, or one of the settings
 * pages the package registered, by name, at `rest` inside it: the rest of the route, with its query
 * and fragment, appended to the page's path. */
export type PackageSettingsView = { section: PackageSectionId } | { page: string; rest: string }

const BASE = '/settings/packages'

/**
 * - `/settings/packages/<package>`: the first section;
 * - `/settings/packages/<package>/<section>`: another section;
 * - `/settings/packages/<package>/<name><rest>`: a settings page of the package. The system keeps
 *   settings pages from taking a section's name.
 */
export function packageSettingsPath(name: string, view: PackageSettingsView) {
  const base = `${BASE}/${encodeURIComponent(name)}`
  if ('page' in view) return `${base}/${view.page}${view.rest}`
  return view.section === PACKAGE_SECTIONS[0].id ? base : `${base}/${view.section}`
}

/** Reads a route, with its query and fragment. */
export function parsePackageSettingsPath(
  url: string,
): { name: string; view: PackageSettingsView } | null {
  const match = /^\/settings\/packages\/([^/?#]+)(?:\/([^/?#]+))?(.*)$/.exec(url)
  if (!match) return null
  const [, encoded, segment, rest] = match
  const name = decodeURIComponent(encoded)
  const section = PACKAGE_SECTIONS.find(({ id }) => id === (segment ?? PACKAGE_SECTIONS[0].id))
  if (section) {
    // Sections have nothing inside them.
    return /^\/?(?:[?#].*)?$/.test(rest) ? { name, view: { section: section.id } } : null
  }
  return segment ? { name, view: { page: segment, rest } } : null
}

/** The path inside the package that a settings page at `rest` shows. */
export function settingsPagePath(pagePath: string, rest: string) {
  const path = pagePath.replace(/\/$/, '') + rest
  return path.startsWith('/') ? path : `/${path}`
}

/** Where `rest` is inside a settings page, for a path inside its package; null when it's outside
 * the page. */
export function settingsPageRest(pagePath: string, path: string): string | null {
  if (path === pagePath) return ''
  const base = pagePath.replace(/\/$/, '')
  if (!path.startsWith(base)) return null
  const rest = path.slice(base.length)
  return rest === '' || /^[/?#]/.test(rest) ? rest : null
}
