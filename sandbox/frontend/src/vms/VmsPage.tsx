import { Banner, Button, Card, CardHeader, EmptyState, Table } from '@brxsys/ui-kit'
import { Monitor, Plus } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { api } from '../api'
import { PHONE_MEDIA, useMedia } from '../media'
import type { Status } from '../StatusPage'
import { navigate } from '../router'
import { CreateVmModal } from './CreateVmModal'
import { usePolling } from './usePolling'
import { resourcesOf, type Vm } from './vm'
import { VmStatus } from './VmStatus'

const REFRESH_MS = 3000
const loadVms = () => api<Vm[]>('vms')
const loadStatus = () => api<Status>('status')

/** A settings page (`/settings/vms`): the VMs, and making new ones. A VM opens as a page of its own.
 * On phones the VMs are cards instead of a table's rows. */
export function VmsPage() {
  const { data: vms, error, reload } = usePolling(loadVms, REFRESH_MS)
  const { data: status } = usePolling(loadStatus, REFRESH_MS * 5)
  const unsupported = status?.state === 'running' && !status.vms
  const [creating, setCreating] = useState(false)
  const open = (vm: Vm) => navigate(`/vms/${vm.name}`)
  const phone = useMedia(PHONE_MEDIA)

  return (
    <div className="settings">
      <Card>
        <CardHeader
          title="VMs"
          actions={
            <Button
              size="sm"
              variant="primary"
              icon={<Plus />}
              disabled={unsupported}
              onClick={() => setCreating(true)}
            >
              New VM
            </Button>
          }
        />
        {unsupported && (
          <Banner title="This host can't run VMs">
            Its kernel needs the vhost_vsock and vhost_net modules loaded.
          </Banner>
        )}
        {error && <Banner title="Couldn't load the VMs">{error}</Banner>}
        {vms === null && !error && (
          <div className="loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {vms?.length === 0 && <EmptyState icon={<Monitor />} title="No VMs yet" />}
        {vms && vms.length > 0 && phone && <VmCards vms={vms} onOpen={open} />}
        {vms && vms.length > 0 && !phone && (
          <Table className="vm-table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Status</th>
                <th>Image</th>
                <th>Resources</th>
                <th>Address</th>
              </tr>
            </thead>
            <tbody>
              {vms.map((vm) => (
                <tr key={vm.name} className="vm-row" onClick={() => open(vm)}>
                  <td className="bx-table-strong">
                    <button
                      type="button"
                      className="vm-link"
                      onClick={(event) => {
                        event.stopPropagation()
                        open(vm)
                      }}
                    >
                      {vm.name}
                    </button>
                  </td>
                  <td>
                    <VmStatus vm={vm} />
                    {vm.status === 'creating' && vm.progress && (
                      <span className="vm-progress">{vm.progress}</span>
                    )}
                  </td>
                  <td>{vm.image ?? '–'}</td>
                  <td>{resourcesOf(vm)}</td>
                  <td className="bx-mono">{vm.addresses[0] ?? '–'}</td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Card>
      <CreateVmModal open={creating} onClose={() => setCreating(false)} onCreated={reload} />
    </div>
  )
}

/** The VMs as cards, one per row: a card opens its VM. */
function VmCards({ vms, onOpen }: { vms: Vm[]; onOpen: (vm: Vm) => void }) {
  return (
    <ul className="vm-cards" aria-label="VMs">
      {vms.map((vm) => {
        const about = [vm.image, resourcesOf(vm)].filter(Boolean).join(' · ')
        return (
          <li key={vm.name}>
            <button type="button" className="vm-card" onClick={() => onOpen(vm)}>
              <span className="vm-card-head">
                <span className="vm-card-name">{vm.name}</span>
                <VmStatus vm={vm} />
              </span>
              {vm.status === 'creating' && vm.progress && (
                <span className="vm-progress">{vm.progress}</span>
              )}
              {about && <span className="vm-card-about">{about}</span>}
              {vm.addresses[0] && <span className="vm-card-address bx-mono">{vm.addresses[0]}</span>}
            </button>
          </li>
        )
      })}
    </ul>
  )
}
