import {
  Banner,
  Button,
  Card,
  CardHeader,
  Code,
  Container,
  DescriptionList,
  EmptyState,
  Modal,
  Nav,
  NavItem,
  Pill,
  type Tone,
} from '@brxsys/ui-kit'
import { Info, KeyRound, ServerOff, SquareTerminal, Trash2 } from '@brxsys/ui-kit/icons'
import { useCallback, useState } from 'react'
import { api, errorMessage } from '../api'
import { tellCore } from '../messages'
import { navigate } from '../router'
import { AUTH_LABELS, addressOf, type Machine, type MachineStatus } from './machine'
import { Terminal } from './Terminal'
import { usePolling } from './usePolling'

export type MachineTab = 'overview' | 'terminal'

const TABS: { id: MachineTab; label: string; Icon: typeof Info }[] = [
  { id: 'overview', label: 'Overview', Icon: Info },
  { id: 'terminal', label: 'Terminal', Icon: SquareTerminal },
]

const REFRESH_MS = 3000

const STATUS: Record<MachineStatus, { label: string; tone: Tone }> = {
  connecting: { label: 'Connecting', tone: 'blue' },
  ready: { label: 'Connected', tone: 'green' },
  unavailable: { label: 'Unavailable', tone: 'rose' },
  host_key_changed: { label: 'Host key changed', tone: 'rose' },
}

/** A machine's page (`/environments/<name>[/terminal]`): the detail iframe of the environment
 * core's page for it, under the core's breadcrumbs. How it's connected, what BRX_URL is on it, a
 * changed host key to accept, its terminal, and removing it. */
export function MachinePage({ name, tab }: { name: string; tab: MachineTab }) {
  const load = useCallback(() => api<Machine>(`machines/${name}`), [name])
  const { data: machine, setData: setMachine, error: loadError, missing } = usePolling(load, REFRESH_MS)
  const [busy, setBusy] = useState<'accept' | 'remove' | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [removing, setRemoving] = useState(false)

  const accept = async (fingerprint: string) => {
    setBusy('accept')
    setActionError(null)
    try {
      setMachine(await api<Machine>(`machines/${name}/host-key`, { method: 'PUT', body: { fingerprint } }))
      tellCore({ type: 'brxsys-environment:changed', name })
    } catch (err) {
      setActionError(errorMessage(err))
    } finally {
      setBusy(null)
    }
  }

  const remove = async () => {
    setBusy('remove')
    setActionError(null)
    try {
      await api(`machines/${name}`, { method: 'DELETE' })
      tellCore({ type: 'brxsys-environment:deleted', name })
    } catch (err) {
      setActionError(errorMessage(err))
    } finally {
      setRemoving(false)
      setBusy(null)
    }
  }

  if (missing) {
    return (
      <Container className="machine-page">
        <EmptyState className="not-found" icon={<ServerOff />} title={`There's no environment called ${name}`} />
      </Container>
    )
  }

  return (
    // The terminal wants the room: on short screens (a phone in landscape, or with the keyboard
    // open) the header goes there. The core's page above shows the name and status.
    <Container className={tab === 'overview' ? 'machine-page' : 'machine-page machine-page--live'}>
      <header className="bx-page-header machine-header">
        <div className="bx-page-header-text">
          {machine && (
            <p className="bx-lead">{[addressOf(machine), machine.os].filter(Boolean).join(' · ')}</p>
          )}
        </div>
        {machine && (
          <div className="bx-page-header-actions">
            <Button variant="soft-danger" icon={<Trash2 />} disabled={busy !== null} onClick={() => setRemoving(true)}>
              Remove
            </Button>
          </div>
        )}
      </header>

      {loadError && <Banner title={`Couldn't load ${name}`}>{loadError}</Banner>}
      {actionError && <Banner title="That didn't work">{actionError}</Banner>}
      {machine?.status === 'host_key_changed' && machine.presented_key && (
        <Banner
          title="Its host key changed"
          icon={<KeyRound />}
          actions={
            <Button
              variant="danger"
              size="sm"
              loading={busy === 'accept'}
              disabled={busy !== null}
              onClick={() => void accept(machine.presented_key!.fingerprint)}
            >
              Accept the new key
            </Button>
          }
        >
          <p className="banner-text">
            It isn't connected to until the new key is accepted. Accept it only if you know why it changed (the
            machine was reinstalled, or its SSH keys renewed): otherwise someone may be in between.
          </p>
          <DescriptionList
            className="key-change"
            items={[
              {
                label: `Accepted (${machine.host_key?.algorithm ?? '?'})`,
                value: machine.host_key?.fingerprint ?? '–',
                mono: true,
              },
              {
                label: `Now (${machine.presented_key.algorithm})`,
                value: machine.presented_key.fingerprint,
                mono: true,
              },
            ]}
          />
        </Banner>
      )}
      {machine?.status === 'unavailable' && (
        <Banner title="It's unavailable">{machine.reason ?? 'It can’t be reached now.'}</Banner>
      )}

      <Nav aria-label={`${name} sections`} className="machine-tabs">
        {TABS.map(({ id, label, Icon }) => (
          <NavItem
            key={id}
            icon={<Icon />}
            active={tab === id}
            onClick={() => navigate(id === 'overview' ? `/environments/${name}` : `/environments/${name}/${id}`)}
          >
            {label}
          </NavItem>
        ))}
      </Nav>

      <div className="machine-body">
        {machine === null && !loadError && (
          <div className="loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {machine && tab === 'overview' && <Overview machine={machine} />}
        {machine &&
          tab === 'terminal' &&
          (machine.status === 'ready' ? (
            <Terminal name={name} />
          ) : (
            <EmptyState
              icon={<SquareTerminal />}
              title="The terminal opens once it's connected"
              description={STATUS[machine.status].label}
            />
          ))}
      </div>

      <Modal
        open={removing}
        onClose={() => busy === null && setRemoving(false)}
        icon={<Trash2 />}
        tone="rose"
        title={`Remove ${name}?`}
        description={removeNote(machine)}
        actions={
          <>
            <Button variant="ghost" disabled={busy !== null} onClick={() => setRemoving(false)}>
              Cancel
            </Button>
            <Button variant="danger" loading={busy === 'remove'} onClick={() => void remove()}>
              Remove
            </Button>
          </>
        }
      />
    </Container>
  )
}

/** What removing the machine leaves on it: the env file with this package's key goes, unless the
 * machine can't be reached for that (or mustn't be, with its host key changed). */
function removeNote(machine: Machine | null): string {
  const envFile = machine?.env_file ?? '~/.config/brxsys/env'
  const stays = 'The machine itself stays as it is, and can be added again.'
  if (machine?.status === 'ready') {
    return `Its shells and connections close, and its env file (with this package's key) is deleted from it. ${stays}`
  }
  if (machine?.status === 'host_key_changed') {
    return `With its host key changed, it isn't connected to, so its env file ${envFile} (with this package's key) stays on it: delete it there yourself. ${stays}`
  }
  return `It isn't connected: removing it tries once to connect and delete its env file ${envFile} (with this package's key). If that fails, the file stays: delete it there yourself. Programs started on it keep running. ${stays}`
}

function Overview({ machine }: { machine: Machine }) {
  const status = STATUS[machine.status]
  const envFile = machine.env_file
  return (
    <div className="machine-cards">
      <Card>
        <DescriptionList
          items={[
            { label: 'Status', value: <Pill tone={status.tone} dot>{status.label}</Pill> },
            { label: 'Address', value: addressOf(machine), mono: true },
            {
              label: 'Signs in with',
              value:
                machine.auth === 'vault'
                  ? `Vault entry ${machine.vault_entry ?? ''}`
                  : `${AUTH_LABELS[machine.auth]} (kept here, encrypted)`,
            },
            {
              label: 'Host key',
              value: machine.host_key ? `${machine.host_key.fingerprint} (${machine.host_key.algorithm})` : '–',
              mono: machine.host_key !== null,
            },
            { label: 'System', value: machine.os ?? '–' },
            {
              label: 'Runs as',
              value: machine.root === null ? '–' : machine.root ? 'root' : `root, through sudo as ${machine.username}`,
            },
            {
              label: 'Connections',
              value: `${machine.connections} open, ${machine.channels} ${machine.channels === 1 ? 'channel' : 'channels'} on them`,
            },
          ]}
        />
      </Card>
      <Card>
        <CardHeader
          title="Access to brx"
          description="BRX_URL and BRX_API_KEY reach the system and its packages from the machine, as from a VM."
        />
        <DescriptionList
          items={[
            { label: 'BRX_URL', value: machine.brx_url, mono: true },
            { label: 'Env file', value: envFile ?? 'Written once it’s connected', mono: envFile !== null },
          ]}
        />
        <p className="bx-field-hint access-note">
          The agent's shells and the terminal read the env file first, and the user's logins through{' '}
          <Code>~/.profile</Code>. BRX_URL is on the machine's loopback only: Docker containers need host networking
          to reach it. Cron jobs and services don't read these files: have them read it themselves
          {envFile ? (
            <>
              , e.g. <Code>. {envFile}</Code>
            </>
          ) : null}
          .
        </p>
      </Card>
    </div>
  )
}
