import { History, Info } from '@brxsys/ui-kit/icons'
import type { Package } from '../../../packages'
import { GeneralSection } from './GeneralSection'
import { SnapshotsSection } from './SnapshotsSection'

export type PackageSectionProps = {
  pkg: Package
  /** Loads the package again, e.g. after something changed its status or version. */
  reload: () => void
}

/** A package's settings sections in menu order. The first is at /settings/packages/<name>, the
 * others at /settings/packages/<name>/<id>. */
export const PACKAGE_SECTIONS = [
  { id: 'general', label: 'General', Icon: Info, Component: GeneralSection },
  { id: 'snapshots', label: 'Snapshots', Icon: History, Component: SnapshotsSection },
] as const

export type PackageSectionId = (typeof PACKAGE_SECTIONS)[number]['id']

export function packageSectionPath(name: string, section: PackageSectionId) {
  const base = `/settings/packages/${encodeURIComponent(name)}`
  return section === PACKAGE_SECTIONS[0].id ? base : `${base}/${section}`
}
