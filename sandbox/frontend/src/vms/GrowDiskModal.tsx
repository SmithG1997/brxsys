import { Banner, Button, Field, Input, Modal } from '@brxsys/ui-kit'
import { HardDrive } from '@brxsys/ui-kit/icons'
import { useState, type FormEvent } from 'react'
import { api, errorMessage } from '../api'
import type { Vm } from './vm'

const GIB = 1024 ** 3
const MAX_GIB = 2048

/** The form for giving a stopped VM a bigger disk. The VM grows its partition and filesystem to
 * fit when it next boots. Mounted while it's open, so it starts afresh each time. */
export function GrowDiskModal({
  vm,
  onClose,
  onGrown,
}: {
  vm: Vm
  onClose: () => void
  onGrown: (vm: Vm) => void
}) {
  const current = vm.disk === null ? null : Math.ceil(vm.disk / GIB)
  // Suggested: 10 GB more than now.
  const [disk, setDisk] = useState(() => Math.min((current ?? 10) + 10, MAX_GIB))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const stopped = vm.status === 'stopped'

  const close = () => {
    if (busy) return
    setError(null)
    onClose()
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    setBusy(true)
    setError(null)
    try {
      onGrown(await api<Vm>(`vms/${vm.name}/disk`, { method: 'PUT', body: { disk_gib: disk } }))
      onClose()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open
      onClose={close}
      icon={<HardDrive />}
      title={`Grow ${vm.name}'s disk`}
      description="The VM uses the new space once it's started again. A disk can't be made smaller."
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="primary"
            type="submit"
            form="grow-disk"
            loading={busy}
            disabled={!stopped}
          >
            Grow
          </Button>
        </>
      }
    >
      <form id="grow-disk" className="create-vm" onSubmit={(event) => void submit(event)}>
        {!stopped && (
          <Banner title="Stop it first">Its disk can only grow while the VM is off.</Banner>
        )}
        {error && <Banner title="Couldn't grow it">{error}</Banner>}
        <Field
          label="Disk (GB)"
          hint={current === null ? undefined : `It has ${current} GB now.`}
        >
          <Input
            type="number"
            min={(current ?? 4) + 1}
            max={MAX_GIB}
            value={disk}
            onChange={(event) => setDisk(event.target.valueAsNumber)}
            disabled={!stopped}
            required
          />
        </Field>
      </form>
    </Modal>
  )
}
