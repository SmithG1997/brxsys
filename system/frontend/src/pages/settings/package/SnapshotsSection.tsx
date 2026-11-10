import {
  Banner,
  Button,
  Card,
  CardHeader,
  EmptyState,
  IconButton,
  Input,
  List,
  ListItem,
  Modal,
  Pill,
  formatBytes,
  formatTimeAgo,
  useToast,
} from '@brxsys/ui-kit'
import { Camera, History, RotateCcw, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useState, type FormEvent } from 'react'
import { useAuth } from '../../../auth/AuthContext'
import type { Package, Snapshot, SnapshotList } from '../../../packages'
import type { PackageSectionProps } from './sections'

/** A restore or delete waiting for confirmation. The snapshot stays set while the dialog closes. */
type Pending = { action: 'restore' | 'delete'; snapshot: Snapshot; open: boolean }

export function SnapshotsSection({ pkg, reload }: PackageSectionProps) {
  const { authFetch } = useAuth()
  const toast = useToast()
  const [list, setList] = useState<SnapshotList | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [reloads, setReloads] = useState(0)
  const [label, setLabel] = useState('')
  const [taking, setTaking] = useState(false)
  const [takeError, setTakeError] = useState<string | null>(null)
  const [pending, setPending] = useState<Pending | null>(null)
  const base = `/api/packages/${encodeURIComponent(pkg.name)}/snapshots`

  useEffect(() => {
    let cancelled = false
    authFetch<SnapshotList>(base).then(
      (next) => {
        if (cancelled) return
        setList(next)
        setLoadError(null)
      },
      (err: unknown) => {
        if (!cancelled) setLoadError(message(err))
      },
    )
    return () => {
      cancelled = true
    }
  }, [authFetch, base, reloads])

  const take = async (event: FormEvent) => {
    event.preventDefault()
    setTaking(true)
    setTakeError(null)
    try {
      await authFetch<Snapshot>(base, { method: 'POST', body: { label } })
      setLabel('')
      toast({ message: 'Snapshot taken' })
      setReloads((count) => count + 1)
      // The package stopped meanwhile; show its status again.
      reload()
    } catch (err) {
      setTakeError(message(err))
    } finally {
      setTaking(false)
    }
  }

  const full = list !== null && list.snapshots.length >= list.limit

  return (
    <>
      <Card>
        <CardHeader
          title="Snapshots"
          aside={list && `${list.snapshots.length} of ${list.limit}`}
          description="A snapshot saves the package with its data, so you can go back to it."
        />

        <form className="snapshot-new" onSubmit={(event) => void take(event)}>
          <Input
            placeholder="Label (optional)"
            aria-label="Snapshot label"
            maxLength={64}
            value={label}
            disabled={taking}
            onChange={(event) => setLabel(event.target.value)}
          />
          <Button
            type="submit"
            variant="primary"
            icon={<Camera />}
            loading={taking}
            disabled={list === null || full}
          >
            Take snapshot
          </Button>
        </form>

        {full && (
          <Banner tone="neutral" title={`${list.limit} snapshots is the most a package keeps`}>
            Delete one to take another.
          </Banner>
        )}
        {takeError && <Banner title="Couldn't take a snapshot">{takeError}</Banner>}
        {loadError && <Banner title="Couldn't load the snapshots">{loadError}</Banner>}

        {list === null && !loadError && (
          <div className="settings-loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {list?.snapshots.length === 0 && <EmptyState icon={<History />} title="No snapshots yet" />}
        {list && list.snapshots.length > 0 && (
          <List>
            {list.snapshots.map((snapshot) => (
              <ListItem
                key={snapshot.id}
                title={
                  <>
                    {snapshot.label ?? 'Snapshot'}
                    <Pill>{snapshot.version}</Pill>
                  </>
                }
                description={`${formatTimeAgo(snapshot.created_at)} · ${formatBytes(snapshot.size)}`}
                actions={
                  <>
                    <Button
                      size="sm"
                      variant="soft"
                      icon={<RotateCcw />}
                      onClick={() => setPending({ action: 'restore', snapshot, open: true })}
                    >
                      Restore…
                    </Button>
                    <IconButton
                      size="sm"
                      variant="ghost"
                      label="Delete snapshot"
                      icon={<Trash2 />}
                      onClick={() => setPending({ action: 'delete', snapshot, open: true })}
                    />
                  </>
                }
              />
            ))}
          </List>
        )}
      </Card>

      {pending && (
        <ConfirmModal
          pkg={pkg}
          pending={pending}
          base={base}
          onClose={() => setPending({ ...pending, open: false })}
          onDone={() => {
            setReloads((count) => count + 1)
            if (pending.action === 'restore') reload()
          }}
        />
      )}
    </>
  )
}

function ConfirmModal({
  pkg,
  pending,
  base,
  onClose,
  onDone,
}: {
  pkg: Package
  pending: Pending
  base: string
  onClose: () => void
  onDone: () => void
}) {
  const { authFetch } = useAuth()
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const { action, snapshot } = pending
  const restoring = action === 'restore'
  const name = snapshot.label ? `“${snapshot.label}”` : `the ${snapshot.version} snapshot`

  const close = () => {
    if (busy) return
    setError(null)
    onClose()
  }

  const confirm = async () => {
    setBusy(true)
    setError(null)
    try {
      if (restoring) {
        await authFetch<Package>(`${base}/${snapshot.id}/restore`, { method: 'POST' })
        toast({ message: `${pkg.name} restored to ${snapshot.version}` })
      } else {
        await authFetch(`${base}/${snapshot.id}`, { method: 'DELETE' })
        toast({ message: 'Snapshot deleted' })
      }
      onClose()
      onDone()
    } catch (err) {
      setError(message(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open={pending.open}
      onClose={close}
      icon={restoring ? <RotateCcw /> : <Trash2 />}
      tone="rose"
      title={restoring ? `Restore ${name}?` : `Delete ${name}?`}
      description={
        restoring
          ? `${pkg.name} goes back to ${snapshot.version}, and its current data is replaced.`
          : "It can't be brought back."
      }
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="danger" loading={busy} onClick={() => void confirm()}>
            {restoring ? 'Restore' : 'Delete'}
          </Button>
        </>
      }
    >
      {error && (
        <Banner title={restoring ? "Couldn't restore" : "Couldn't delete"}>{error}</Banner>
      )}
    </Modal>
  )
}

function message(err: unknown) {
  return err instanceof Error ? err.message : String(err)
}
