import { Button, Card, CardHeader, DescriptionList, Pill, formatTimeAgo } from '@brxsys/ui-kit'
import { useState } from 'react'
import { PERMISSIONS, statusPill } from '../../../packages'
import { navigate } from '../../../router'
import type { PackageSectionProps } from './sections'
import { UninstallModal } from './UninstallModal'

export function GeneralSection({ pkg }: PackageSectionProps) {
  const [uninstallOpen, setUninstallOpen] = useState(false)
  const status = statusPill(pkg.status)

  return (
    <>
      <Card>
        <CardHeader title="General" />
        <DescriptionList
          items={[
            { label: 'Version', value: pkg.version },
            {
              label: 'Status',
              value: (
                <Pill tone={status.tone} dot>
                  {status.label}
                </Pill>
              ),
            },
            {
              label: 'Permissions',
              value:
                pkg.permissions.length > 0 ? (
                  <span className="package-permissions">
                    {pkg.permissions.map((permission) => (
                      <Pill key={permission} tone="peach">
                        {PERMISSIONS[permission]?.label ?? permission}
                      </Pill>
                    ))}
                  </span>
                ) : (
                  'None'
                ),
            },
            { label: 'Installed', value: formatTimeAgo(pkg.installed_at) },
            { label: 'Updated', value: formatTimeAgo(pkg.updated_at) },
          ]}
        />
      </Card>

      <Card>
        <CardHeader
          title="Uninstall"
          description="Its data is kept, so you can install it again later. Its snapshots are deleted."
          actions={
            <Button variant="soft-danger" onClick={() => setUninstallOpen(true)}>
              Uninstall…
            </Button>
          }
        />
      </Card>

      <UninstallModal
        pkg={pkg}
        open={uninstallOpen}
        onClose={() => setUninstallOpen(false)}
        onUninstalled={() => navigate('/settings/packages', { replace: true })}
      />
    </>
  )
}
