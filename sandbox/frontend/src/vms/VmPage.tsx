import {
  Banner,
  Breadcrumbs,
  Button,
  Card,
  Container,
  DescriptionList,
  EmptyState,
  Modal,
  Nav,
  NavItem,
  PageHeader,
  formatTimeAgo,
} from '@brxsys/ui-kit'
import {
  HardDrive,
  Info,
  Monitor,
  MonitorOff,
  Play,
  RotateCcw,
  Square,
  SquareTerminal,
  Trash2,
} from '@brxsys/ui-kit/icons'
import { useCallback, useState, type ReactNode } from 'react'
import { api, errorMessage } from '../api'
import { navigate } from '../router'
import { GrowDiskModal } from './GrowDiskModal'
import { Screen } from './Screen'
import { Terminal } from './Terminal'
import { usePolling } from './usePolling'
import { resourcesOf, type Vm } from './vm'
import { VmStatus } from './VmStatus'

export type VmTab = 'overview' | 'terminal' | 'screen'

const TABS: { id: VmTab; label: string; Icon: typeof Info }[] = [
  { id: 'overview', label: 'Overview', Icon: Info },
  { id: 'terminal', label: 'Terminal', Icon: SquareTerminal },
  { id: 'screen', label: 'Screen', Icon: Monitor },
]

const REFRESH_MS = 3000

type Action = 'start' | 'stop' | 'restart'

/** A VM as a page of its own (`/vms/<name>[/<tab>]`): what it is, controlling it, its terminal and
 * its screen. */
export function VmPage({ name, tab }: { name: string; tab: VmTab }) {
  const load = useCallback(() => api<Vm>(`vms/${name}`), [name])
  const { data: vm, setData: setVm, error: loadError, missing } = usePolling(load, REFRESH_MS)
  const [busy, setBusy] = useState<Action | 'delete' | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [deleting, setDeleting] = useState(false)
  const [growing, setGrowing] = useState(false)
  const back = () => navigate('/settings/vms')

  const act = async (action: Action) => {
    setBusy(action)
    setActionError(null)
    try {
      setVm(await api<Vm>(`vms/${name}/state`, { method: 'PUT', body: { action } }))
    } catch (err) {
      setActionError(errorMessage(err))
    } finally {
      setBusy(null)
    }
  }

  const remove = async () => {
    setBusy('delete')
    setActionError(null)
    try {
      await api(`vms/${name}`, { method: 'DELETE' })
      back()
    } catch (err) {
      setActionError(errorMessage(err))
      setDeleting(false)
      setBusy(null)
    }
  }

  if (missing) {
    return (
      <Container className="vm-page">
        <EmptyState
          className="not-found"
          icon={<MonitorOff />}
          title={`There's no VM called ${name}`}
          action={<Button onClick={back}>Back to VMs</Button>}
        />
      </Container>
    )
  }

  const status = vm?.status
  const made = vm !== null && status !== 'creating' && status !== 'failed'
  const changing = status === 'starting' || status === 'stopping'

  return (
    // The terminal and the screen want the room: on short screens (a phone in landscape, or with
    // the keyboard open) the header keeps just the breadcrumbs there.
    <Container className={tab === 'overview' ? 'vm-page' : 'vm-page vm-page--live'}>
      <PageHeader
        breadcrumbs={<Breadcrumbs items={[{ label: 'VMs', onClick: back }, { label: name }]} />}
        title={
          <span className="vm-title">
            <span className="vm-title-name" title={name}>
              {name}
            </span>
            {vm && <VmStatus vm={vm} />}
          </span>
        }
        description={vm && made ? [vm.image, resourcesOf(vm)].filter(Boolean).join(' · ') : null}
        actions={
          vm && (
            <>
              {made && status !== 'running' && (
                <Button
                  variant="primary"
                  icon={<Play />}
                  loading={busy === 'start'}
                  disabled={busy !== null || changing}
                  onClick={() => void act('start')}
                >
                  Start
                </Button>
              )}
              {status === 'running' && (
                <>
                  <Button
                    icon={<Square />}
                    loading={busy === 'stop'}
                    disabled={busy !== null}
                    onClick={() => void act('stop')}
                  >
                    Stop
                  </Button>
                  <Button
                    icon={<RotateCcw />}
                    loading={busy === 'restart'}
                    disabled={busy !== null}
                    onClick={() => void act('restart')}
                  >
                    Restart
                  </Button>
                </>
              )}
              {made && (
                <Button
                  icon={<HardDrive />}
                  disabled={busy !== null}
                  onClick={() => setGrowing(true)}
                >
                  Grow disk
                </Button>
              )}
              {status !== 'creating' && (
                <Button
                  variant="soft-danger"
                  icon={<Trash2 />}
                  disabled={busy !== null}
                  onClick={() => setDeleting(true)}
                >
                  Delete
                </Button>
              )}
            </>
          )
        }
      />

      {loadError && <Banner title="Couldn't load the VM">{loadError}</Banner>}
      {actionError && <Banner title="That didn't work">{actionError}</Banner>}

      <Nav aria-label={`${name} sections`} className="vm-tabs">
        {TABS.map(({ id, label, Icon }) => (
          <NavItem
            key={id}
            icon={<Icon />}
            active={tab === id}
            onClick={() => navigate(id === 'overview' ? `/vms/${name}` : `/vms/${name}/${id}`)}
          >
            {label}
          </NavItem>
        ))}
      </Nav>

      <div className="vm-body">
        {vm === null && !loadError && (
          <div className="loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {vm && tab === 'overview' && <Overview vm={vm} />}
        {vm && tab === 'terminal' && (
          <Live vm={vm} what="terminal" icon={<SquareTerminal />} needsAgent>
            <Terminal name={name} />
          </Live>
        )}
        {vm && tab === 'screen' && (
          <Live vm={vm} what="screen" icon={<Monitor />}>
            <Screen name={name} />
          </Live>
        )}
      </div>

      {vm && made && growing && (
        <GrowDiskModal
          vm={vm}
          onClose={() => setGrowing(false)}
          onGrown={setVm}
        />
      )}

      <Modal
        open={deleting}
        onClose={() => busy === null && setDeleting(false)}
        icon={<Trash2 />}
        tone="rose"
        title={`Delete ${name}?`}
        description="Its disk is deleted with it, and it can't be undone."
        actions={
          <>
            <Button variant="ghost" disabled={busy !== null} onClick={() => setDeleting(false)}>
              Cancel
            </Button>
            <Button variant="danger" loading={busy === 'delete'} onClick={() => void remove()}>
              Delete
            </Button>
          </>
        }
      />
    </Container>
  )
}

function Overview({ vm }: { vm: Vm }) {
  if (vm.status === 'failed') {
    return <Banner title="It couldn't be made">{vm.error}</Banner>
  }
  return (
    <Card>
      <DescriptionList
        items={[
          ...(vm.status === 'creating'
            ? [{ label: 'Progress', value: vm.progress ?? 'Starting…' }]
            : []),
          { label: 'Image', value: vm.image ?? '–' },
          { label: 'Resources', value: resourcesOf(vm) || '–' },
          {
            label: 'Address',
            value: vm.addresses.length > 0 ? vm.addresses.join(', ') : '–',
            mono: vm.addresses.length > 0,
          },
          { label: 'Created', value: vm.created_at ? formatTimeAgo(vm.created_at) : '–' },
        ]}
      />
    </Card>
  )
}

/** The terminal or the screen, once the VM is far enough for it. */
function Live({
  vm,
  what,
  icon,
  needsAgent = false,
  children,
}: {
  vm: Vm
  what: string
  icon: ReactNode
  needsAgent?: boolean
  children: ReactNode
}) {
  if (vm.status !== 'running') {
    return <EmptyState icon={icon} title={`Start the VM to see its ${what}`} />
  }
  if (needsAgent && !vm.agent) {
    return (
      <EmptyState
        icon={<span className="bx-spinner" aria-hidden />}
        title="Waiting for it to boot"
        description="The terminal opens once the VM is up."
      />
    )
  }
  return children
}
