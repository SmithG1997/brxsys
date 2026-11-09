import { Box, KeyRound } from '@brxsys/ui-kit/icons'
import { ApiTokensSection } from './ApiTokensSection'
import { PackagesSection } from './PackagesSection'

/** Settings sections in menu order; each is a page at /settings/<id>. */
export const SETTINGS_SECTIONS = [
  { id: 'packages', label: 'Packages', Icon: Box, Component: PackagesSection },
  { id: 'api-tokens', label: 'API tokens', Icon: KeyRound, Component: ApiTokensSection },
] as const

export type SettingsSectionId = (typeof SETTINGS_SECTIONS)[number]['id']
