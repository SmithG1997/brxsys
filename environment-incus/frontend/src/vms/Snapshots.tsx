import {
  Banner,
  Button,
  Card,
  CardHeader,
  EmptyState,
  Field,
  Input,
  List,
  ListItem,
  Modal,
  formatTimeAgo,
} from '@brxsys/ui-kit'
import { Camera, History, Trash2 } from '@brxsys/ui-kit/icons'
import { useCallback, useState, type FormEvent } from 'react'
import { api, errorMessage } from '../api'
import { tellCore } from '../messages'
import { usePolling } from './usePolling'
import { kindOf, type Vm } from './vm'

type Snapshot = { name: string; created_at: string | null }

const REFRESH_MS = 10000

/** What's asked to be confirmed: restoring or deleting a snapshot. */
type Confirm = { action: 'restore' | 'delete'; snapshot: string }

/** A VM's or container's snapshots of its disk: taking one, restoring one (Incus stops it for it
 * and starts it again) and deleting one. */
export function Snapshots({ vm, onChanged }: { vm: Vm; onChanged: () => void }) {
  const load = useCallback(() => api<Snapshot[]>(`vms/${vm.name}/snapshots`), [vm.name])
  const { data: snapshots, error: loadError, reload } = usePolling(load, REFRESH_MS)
  const [taking, setTaking] = useState(false)
  const [name, setName] = useState('')
  const [confirm, setConfirm] = useState<Confirm | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const run = async (work: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await work()
      reload()
      return true
    } catch (err) {
      setError(errorMessage(err))
      return false
    } finally {
      setBusy(false)
    }
  }

  const take = async (event: FormEvent) => {
    event.preventDefault()
    const done = await run(() =>
      api(`vms/${vm.name}/snapshots`, { method: 'POST', body: { name: name.trim() } }),
    )
    if (done) {
      setTaking(false)
      setName('')
    }
  }

  const confirmed = async ({ action, snapshot }: Confirm) => {
    const path = `vms/${vm.name}/snapshots/${snapshot}`
    const done = await run(() =>
      action === 'restore' ? api(`${path}/restore`, { method: 'POST' }) : api(path, { method: 'DELETE' }),
    )
    setConfirm(null)
    if (done && action === 'restore') {
      onChanged()
      tellCore({ type: 'brxsys-environment:changed', name: vm.name })
    }
  }

  return (
    <Card>
      <CardHeader
        title="Snapshots"
        description={`Its disk as it was. Restoring one restarts a running ${kindOf(vm)}.`}
        actions={
          <Button size="sm" icon={<Camera />} disabled={busy} onClick={() => setTaking(true)}>
            Take snapshot
          </Button>
        }
      />
      {loadError && <Banner title="Couldn't load the snapshots">{loadError}</Banner>}
      {error && !taking && <Banner title="That didn't work">{error}</Banner>}
      {snapshots === null && !loadError && (
        <div className="loading">
          <span className="bx-spinner" aria-label="Loading" />
        </div>
      )}
      {snapshots?.length === 0 && <EmptyState icon={<Camera />} title="No snapshots yet" />}
      {snapshots && snapshots.length > 0 && (
        <List>
          {snapshots.map((snapshot) => (
            <ListItem
              key={snapshot.name}
              title={snapshot.name}
              meta={snapshot.created_at ? formatTimeAgo(snapshot.created_at) : undefined}
              actions={
                <>
                  <Button
                    size="sm"
                    icon={<History />}
                    disabled={busy}
                    onClick={() => setConfirm({ action: 'restore', snapshot: snapshot.name })}
                  >
                    Restore
                  </Button>
                  <Button
                    size="sm"
                    variant="soft-danger"
                    icon={<Trash2 />}
                    aria-label={`Delete ${snapshot.name}`}
                    disabled={busy}
                    onClick={() => setConfirm({ action: 'delete', snapshot: snapshot.name })}
                  />
                </>
              }
            />
          ))}
        </List>
      )}

      <Modal
        open={taking}
        onClose={() => !busy && setTaking(false)}
        icon={<Camera />}
        title="Take a snapshot"
        description="Of its disk as it is now; not of what runs in it."
        actions={
          <>
            <Button variant="ghost" disabled={busy} onClick={() => setTaking(false)}>
              Cancel
            </Button>
            <Button variant="primary" type="submit" form="take-snapshot" loading={busy}>
              Take it
            </Button>
          </>
        }
      >
        <form id="take-snapshot" className="create-form" onSubmit={(event) => void take(event)}>
          {error && <Banner title="Couldn't take it">{error}</Banner>}
          <Field label="Name" hint="Optional: Incus names it snap0, snap1… otherwise.">
            <Input
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="before-upgrade"
              autoComplete="off"
              spellCheck={false}
            />
          </Field>
        </form>
      </Modal>

      {/* Mounted only with something to confirm, so it never reads "Restore undefined?". */}
      {confirm && (
        <Modal
          open
          onClose={() => !busy && setConfirm(null)}
          icon={confirm.action === 'delete' ? <Trash2 /> : <History />}
          tone={confirm.action === 'delete' ? 'rose' : undefined}
          title={confirm.action === 'delete' ? `Delete ${confirm.snapshot}?` : `Restore ${confirm.snapshot}?`}
          description={
            confirm.action === 'delete'
              ? "It can't be undone."
              : `The disk goes back to how it was then, and what changed since is lost. A running ${kindOf(vm)} is stopped for it and started again.`
          }
          actions={
            <>
              <Button variant="ghost" disabled={busy} onClick={() => setConfirm(null)}>
                Cancel
              </Button>
              <Button
                variant={confirm.action === 'delete' ? 'danger' : 'primary'}
                loading={busy}
                onClick={() => void confirmed(confirm)}
              >
                {confirm.action === 'delete' ? 'Delete' : 'Restore'}
              </Button>
            </>
          }
        />
      )}
    </Card>
  )
}
