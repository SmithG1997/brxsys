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
 * pages the package registered, by id. */
export type PackageSettingsView = { section: PackageSectionId } | { page: number }

const BASE = '/settings/packages'

/**
 * - `/settings/packages/<name>`: the first section;
 * - `/settings/packages/<name>/<section>`: another section;
 * - `/settings/packages/<name>/pages/<id>`: a settings page of the package.
 */
export function packageSettingsPath(name: string, view: PackageSettingsView) {
  const base = `${BASE}/${encodeURIComponent(name)}`
  if ('page' in view) return `${base}/pages/${view.page}`
  return view.section === PACKAGE_SECTIONS[0].id ? base : `${base}/${view.section}`
}

export function parsePackageSettingsPath(
  path: string,
): { name: string; view: PackageSettingsView } | null {
  const match = /^\/settings\/packages\/([^/]+)(?:\/([^/]+)(?:\/(\d+))?)?\/?$/.exec(path)
  if (!match) return null
  const [, encoded, segment, pageId] = match
  const name = decodeURIComponent(encoded)
  if (segment === 'pages') return pageId ? { name, view: { page: Number(pageId) } } : null
  if (pageId) return null
  const section = PACKAGE_SECTIONS.find(({ id }) => id === (segment ?? PACKAGE_SECTIONS[0].id))
  return section ? { name, view: { section: section.id } } : null
}
