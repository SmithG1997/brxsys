import { Button, IconButton, Modal, Select, useToast, type Tone } from '@brxsys/ui-kit'
import { Plus, Shapes, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { api, type TaskType } from './api'
import { TONES } from './BoardSettings'
import { TypeIcon, TYPE_ICONS } from './taskTypes'

type Props = {
  open: boolean
  types: TaskType[]
  onClose: () => void
  onChanged: () => void
}

/** The kinds of task every board offers: name, colour and icon. */
export function TypesDialog({ open, types, onClose, onChanged }: Props) {
  const toast = useToast()
  const [name, setName] = useState('')

  const run = async (change: () => Promise<unknown>) => {
    try {
      await change()
      onChanged()
      return true
    } catch (err) {
      toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })
      return false
    }
  }

  return (
    <Modal
      open={open}
      onClose={onClose}
      className="settings-modal"
      icon={<Shapes />}
      title="Task types"
      description="The same on every board. A type in use can't be deleted."
      actions={
        <Button variant="primary" onClick={onClose}>
          Done
        </Button>
      }
    >
      <ol className="type-list">
        {types.map((type) => (
          <li key={type.id}>
            <TypeIcon type={type} />
            <TypeName type={type} onRename={(next) => void run(() => api.updateType(type.id, { name: next }))} />
            <Select value={type.color} aria-label={`Colour of ${type.name}`} onChange={(event) => void run(() => api.updateType(type.id, { color: event.target.value as Tone }))}>
              {TONES.map((tone) => (
                <option key={tone} value={tone}>
                  {tone}
                </option>
              ))}
            </Select>
            <Select value={type.icon} aria-label={`Icon of ${type.name}`} onChange={(event) => void run(() => api.updateType(type.id, { icon: event.target.value }))}>
              {Object.keys(TYPE_ICONS).map((icon) => (
                <option key={icon} value={icon}>
                  {icon}
                </option>
              ))}
            </Select>
            <IconButton size="sm" variant="ghost" label={`Delete ${type.name}`} icon={<Trash2 />} onClick={() => void run(() => api.deleteType(type.id))} />
          </li>
        ))}
      </ol>
      <form
        className="inline-form"
        onSubmit={(event) => {
          event.preventDefault()
          if (name.trim()) void run(() => api.createType(name.trim(), 'neutral', 'star')).then((ok) => ok && setName(''))
        }}
      >
        <input className="inline-input" value={name} maxLength={40} placeholder="New type, e.g. Spike" aria-label="New type" onChange={(event) => setName(event.target.value)} />
        <Button size="sm" type="submit" icon={<Plus />} disabled={!name.trim()}>
          Add type
        </Button>
      </form>
    </Modal>
  )
}

function TypeName({ type, onRename }: { type: TaskType; onRename: (name: string) => void }) {
  const [value, setValue] = useState(type.name)
  useEffect(() => setValue(type.name), [type.name])
  return (
    <input
      className="inline-input"
      value={value}
      maxLength={40}
      aria-label={`Name of ${type.name}`}
      onChange={(event) => setValue(event.target.value)}
      onBlur={() => {
        if (value.trim() && value.trim() !== type.name) onRename(value.trim())
        else setValue(type.name)
      }}
      onKeyDown={(event) => event.key === 'Enter' && event.currentTarget.blur()}
    />
  )
}
