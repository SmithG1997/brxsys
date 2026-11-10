import { Banner, Button, Card, CardHeader, EmptyState, Table } from '@brxsys/ui-kit'
import { Monitor, Plus } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { api } from '../api'
import type { Status } from '../StatusPage'
import { navigate } from '../router'
import { CreateVmModal } from './CreateVmModal'
import { usePolling } from './usePolling'
import { resourcesOf, type Vm } from './vm'
import { VmStatus } from './VmStatus'

const REFRESH_MS = 3000
const loadVms = () => api<Vm[]>('vms')
const loadStatus = () => api<Status>('status')

/** A settings page (`/settings/vms`): the VMs, and making new ones. A VM opens as a page of its own. */
export function VmsPage() {
  const { data: vms, error, reload } = usePolling(loadVms, REFRESH_MS)
  const { data: status } = usePolling(loadStatus, REFRESH_MS * 5)
  const unsupported = status?.state === 'running' && !status.vms
  const [creating, setCreating] = useState(false)
  const open = (vm: Vm) => navigate(`/vms/${vm.name}`)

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
        {vms && vms.length > 0 && (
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
