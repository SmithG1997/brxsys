import { Banner, Button, Field, Input, Select } from '@brxsys/ui-kit'
import { useEffect, useState, type FormEvent } from 'react'
import { api, errorMessage } from '../api'
import { reportHeight, tellCore } from '../messages'
import type { Image } from './vm'

const DEFAULTS = { cpus: 2, memory: 4, disk: 20 }

/** As the provider API's `valid_name`: the backend (and the core) check it too. */
const NAME = /^[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$/

/** The types of environment Incus can make here: only VMs for now, containers come next. */
const TYPES = [{ id: 'virtual-machine', name: 'Virtual machine' }] as const

/**
 * The create form (`/create`): step 2 of the environment core's *New environment* modal, in its
 * iframe. The VM is made in the background; the core opens its page once it's made the request,
 * where it shows as creating. The modal has its own Cancel, and this form one too for when it's
 * opened on its own.
 */
export function CreateForm() {
  const [images, setImages] = useState<Image[] | null>(null)
  const [name, setName] = useState('')
  const [type, setType] = useState<string>(TYPES[0].id)
  const [image, setImage] = useState('')
  const [cpus, setCpus] = useState(DEFAULTS.cpus)
  const [memory, setMemory] = useState(DEFAULTS.memory)
  const [disk, setDisk] = useState(DEFAULTS.disk)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(reportHeight, [])
  useEffect(() => {
    api<Image[]>('images').then(setImages, (err: unknown) => setError(errorMessage(err)))
  }, [])

  const trimmed = name.trim()
  const nameError =
    trimmed !== '' && !NAME.test(trimmed)
      ? 'Up to 63 lowercase letters, digits and dashes, starting with a letter and not ending with a dash.'
      : undefined

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (nameError) return
    setBusy(true)
    setError(null)
    try {
      // Listed (as creating) as soon as this answers, as the core needs before `created`.
      await api('vms', {
        method: 'POST',
        body: {
          name: trimmed,
          type,
          image: image || images?.[0]?.id,
          cpus,
          memory_gib: memory,
          disk_gib: disk,
        },
      })
      tellCore({ type: 'brxsys-environment:created', name: trimmed })
    } catch (err) {
      setError(errorMessage(err))
      setBusy(false)
    }
  }

  return (
    <form className="create-form" onSubmit={(event) => void submit(event)}>
      {error && <Banner title="Couldn't create it">{error}</Banner>}
      <Field label="Name" hint={nameError ? undefined : 'Lowercase letters, digits and dashes.'} error={nameError}>
        <Input
          value={name}
          onChange={(event) => setName(event.target.value)}
          placeholder="dev"
          required
          autoFocus
          autoComplete="off"
          spellCheck={false}
        />
      </Field>
      <Field label="Type" hint="Containers come later.">
        <Select value={type} onChange={(event) => setType(event.target.value)}>
          {TYPES.map((type) => (
            <option key={type.id} value={type.id}>
              {type.name}
            </option>
          ))}
        </Select>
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
      <div className="create-form-resources">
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
      <div className="create-form-actions">
        <Button variant="ghost" disabled={busy} onClick={() => tellCore({ type: 'brxsys-environment:cancel' })}>
          Cancel
        </Button>
        <Button variant="primary" type="submit" loading={busy} disabled={!images}>
          Create
        </Button>
      </div>
    </form>
  )
}
