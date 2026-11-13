import { Nav, NavItem, PageHeader } from '@brxsys/ui-kit'
import { useRef } from 'react'
import { navigate } from '../router'
import { useScrollActiveIntoView } from '../useScrollActiveIntoView'
import { SETTINGS_SECTIONS, type SettingsSectionId } from './settings/sections'

export function SettingsPage({ section }: { section: SettingsSectionId }) {
  const current = SETTINGS_SECTIONS.find(({ id }) => id === section) ?? SETTINGS_SECTIONS[0]
  const nav = useRef<HTMLElement>(null)
  useScrollActiveIntoView(nav, current.id)

  return (
    <>
      <PageHeader title="Settings" />
      <div className="settings-layout">
        <Nav
          ref={nav}
          orientation="vertical"
          aria-label="Settings sections"
          className="settings-nav settings-tabs"
        >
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
