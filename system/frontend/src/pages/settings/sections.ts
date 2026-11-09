import { Box } from '@brxsys/ui-kit/icons'
import { PackagesSection } from './PackagesSection'

/** Settings sections in menu order; each is a page at /settings/<id>. */
export const SETTINGS_SECTIONS = [
  { id: 'packages', label: 'Packages', Icon: Box, Component: PackagesSection },
] as const

export type SettingsSectionId = (typeof SETTINGS_SECTIONS)[number]['id']
