import { Nav, NavItem, PageHeader } from '@brxsys/ui-kit'
import { navigate } from '../router'
import { SETTINGS_SECTIONS, type SettingsSectionId } from './settings/sections'

export function SettingsPage({ section }: { section: SettingsSectionId }) {
  const current = SETTINGS_SECTIONS.find(({ id }) => id === section) ?? SETTINGS_SECTIONS[0]

  return (
    <>
      <PageHeader title="Settings" />
      <div className="settings-layout">
        <Nav orientation="vertical" aria-label="Settings sections" className="settings-nav">
          {SETTINGS_SECTIONS.map(({ id, label, Icon }) => (
            <NavItem
              key={id}
              icon={<Icon />}
              active={id === current.id}
              onClick={() => navigate(`/settings/${id}`)}
            >
              {label}
            </NavItem>
          ))}
        </Nav>
        <div className="settings-content">
          <current.Component />
        </div>
      </div>
    </>
  )
}
