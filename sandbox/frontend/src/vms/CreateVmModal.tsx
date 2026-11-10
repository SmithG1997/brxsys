import { Banner, Button, Field, Input, Modal, Select } from '@brxsys/ui-kit'
import { Monitor } from '@brxsys/ui-kit/icons'
import { useEffect, useState, type FormEvent } from 'react'
import { api, errorMessage } from '../api'
import type { Image } from './vm'

const DEFAULTS = { cpus: 2, memory: 4, disk: 20 }

/** The form for a new VM; it's made in the background, and shows up in the list meanwhile. */
export function CreateVmModal({
  open,
  onClose,
  onCreated,
}: {
  open: boolean
  onClose: () => void
  onCreated: () => void
}) {
  const [images, setImages] = useState<Image[] | null>(null)
  const [name, setName] = useState('')
  const [image, setImage] = useState('')
  const [cpus, setCpus] = useState(DEFAULTS.cpus)
  const [memory, setMemory] = useState(DEFAULTS.memory)
  const [disk, setDisk] = useState(DEFAULTS.disk)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!open || images) return
    api<Image[]>('images').then(setImages, (err: unknown) => setError(errorMessage(err)))
  }, [open, images])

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
      await api('vms', {
        method: 'POST',
        body: {
          name: name.trim(),
          image: image || images?.[0]?.id,
          cpus,
          memory_gib: memory,
          disk_gib: disk,
        },
      })
      setName('')
      onCreated()
      onClose()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open={open}
      onClose={close}
      icon={<Monitor />}
      title="New VM"
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="primary" type="submit" form="create-vm" loading={busy}>
            Create
          </Button>
        </>
      }
    >
      <form id="create-vm" className="create-vm" onSubmit={(event) => void submit(event)}>
        {error && <Banner title="Couldn't create it">{error}</Banner>}
        <Field label="Name" hint="Lowercase letters, digits and dashes.">
          <Input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="dev"
            required
            autoComplete="off"
            spellCheck={false}
          />
        </Field>
        <Field label="Image">
          <Select
            value={image || images?.[0]?.id || ''}
            onChange={(event) => setImage(event.target.value)}
            disabled={!images}
          >
            {images?.map((image) => (
              <option key={image.id} value={image.id}>
                {image.name}
              </option>
            ))}
          </Select>
        </Field>
        <div className="create-vm-resources">
          <Field label="CPUs">
            <Input
              type="number"
              min={1}
              max={64}
              value={cpus}
              onChange={(event) => setCpus(event.target.valueAsNumber)}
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
              required
            />
          </Field>
          <Field label="Disk (GB)">
            <Input
              type="number"
              min={5}
              max={2048}
              value={disk}
              onChange={(event) => setDisk(event.target.valueAsNumber)}
              required
            />
          </Field>
        </div>
      </form>
    </Modal>
  )
}
