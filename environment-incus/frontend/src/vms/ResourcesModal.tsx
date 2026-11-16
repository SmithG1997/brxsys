import { Banner, Button, Field, Input, Modal } from '@brxsys/ui-kit'
import { Gauge } from '@brxsys/ui-kit/icons'
import { useState, type FormEvent } from 'react'
import { api, errorMessage } from '../api'
import type { Vm } from './vm'

const GIB = 1024 ** 3

/** The form for a stopped VM's CPUs, memory and disk. A disk only grows; the VM grows its partition
 * and filesystem to fit when it next boots. Mounted while it's open, so it starts afresh each time. */
export function ResourcesModal({
  vm,
  onClose,
  onChanged,
}: {
  vm: Vm
  onClose: () => void
  onChanged: (vm: Vm) => void
}) {
  const currentDisk = vm.disk === null ? null : Math.ceil(vm.disk / GIB)
  const [cpus, setCpus] = useState(vm.cpus ?? 2)
  const [memory, setMemory] = useState(vm.memory === null ? 4 : Math.ceil(vm.memory / GIB))
  const [disk, setDisk] = useState(currentDisk ?? 20)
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
      onChanged(
        await api<Vm>(`vms/${vm.name}/resources`, {
          method: 'PUT',
          body: {
            cpus,
            memory_gib: memory,
            // Only when it grows: a disk that isn't a whole number of GB isn't touched.
            disk_gib: currentDisk === null || disk > currentDisk ? disk : undefined,
          },
        }),
      )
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
      icon={<Gauge />}
      title={`${vm.name}'s resources`}
      description="The VM uses them once it's started again. A disk can't be made smaller."
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="primary" type="submit" form="resources" loading={busy} disabled={!stopped}>
            Save
          </Button>
        </>
      }
    >
      <form id="resources" className="create-form" onSubmit={(event) => void submit(event)}>
        {!stopped && <Banner title="Stop it first">Its resources can only change while the VM is off.</Banner>}
        {error && <Banner title="Couldn't change them">{error}</Banner>}
        <div className="create-form-resources">
          <Field label="CPUs">
            <Input
              type="number"
              min={1}
              max={64}
              value={cpus}
              onChange={(event) => setCpus(event.target.valueAsNumber)}
              disabled={!stopped}
              required
            />
          </Field>
          <Field label="Memory (GB)">
            <Input
              type="number"
              min={1}
              max={256}
              value={memory}
              onChange={(event) => setMemory(event.target.valueAsNumber)}
              disabled={!stopped}
              required
            />
          </Field>
          <Field label="Disk (GB)" hint={currentDisk === null ? undefined : `${currentDisk} GB now.`}>
            <Input
              type="number"
              min={currentDisk ?? 5}
              max={2048}
              value={disk}
              onChange={(event) => setDisk(event.target.valueAsNumber)}
              disabled={!stopped}
              required
            />
          </Field>
        </div>
      </form>
    </Modal>
  )
}
