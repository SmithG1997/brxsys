import { Button, Modal } from '@brxsys/ui-kit'
import { ArrowLeft, ChevronRight, Plus } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import type { Provider } from './environments'
import { ProviderFrame } from './ProviderFrame'

/** The create iframe's height until it says how tall it is. */
const DEFAULT_HEIGHT = 320
const MAX_HEIGHT = 640

type NewEnvironmentModalProps = {
  open: boolean
  /** The providers that can make environments now. */
  providers: Provider[]
  onClose: () => void
  /** A provider made `name`. */
  onCreated: (name: string) => void
}

/**
 * Making an environment: step 1 picks the provider (skipped when there's one), step 2 is its own
 * create form, in an iframe. The form checks the name with the core and tells this page when it
 * made the environment, or when it's cancelled.
 */
export function NewEnvironmentModal({ open, providers, onClose, onCreated }: NewEnvironmentModalProps) {
  const [chosen, setChosen] = useState<Provider | null>(null)
  const [height, setHeight] = useState(DEFAULT_HEIGHT)
  const [wasOpen, setWasOpen] = useState(open)
  const provider = chosen ?? (providers.length === 1 ? providers[0] : null)

  // Each opening starts again at step 1: reset when it closes, while rendering (not in an effect).
  if (open !== wasOpen) {
    setWasOpen(open)
    if (!open) {
      setChosen(null)
      setHeight(DEFAULT_HEIGHT)
    }
  }

  return (
    <Modal
      open={open}
      onClose={onClose}
      icon={<Plus />}
      title={provider ? `New environment: ${provider.name}` : 'New environment'}
      description={provider ? undefined : 'Where should it run?'}
      className="new-environment"
      actions={
        // Its own way out, also in step 2: the provider's form may have none, or not load.
        <>
          {provider && providers.length > 1 && (
            <Button variant="ghost" icon={<ArrowLeft />} onClick={() => setChosen(null)}>
              Back
            </Button>
          )}
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
        </>
      }
    >
      {open && !provider && (
        <ul className="provider-choices" aria-label="Providers">
          {providers.map((option) => (
            <li key={option.package}>
              <button
                type="button"
                className="provider-choice"
                onClick={() => {
                  setHeight(DEFAULT_HEIGHT)
                  setChosen(option)
                }}
              >
                <span>
                  <span className="provider-choice-name">{option.name}</span>
                  <span className="provider-choice-package">{option.package}</span>
                </span>
                <ChevronRight />
              </button>
            </li>
          ))}
          {providers.length === 0 && (
            <li className="provider-none">
              No provider can make environments now. Install one, such as environment-incus.
            </li>
          )}
        </ul>
      )}
      {open && provider?.create_url && (
        <ProviderFrame
          key={provider.package}
          provider={provider.package}
          path={provider.create_url}
          title={`New ${provider.name} environment`}
          className="create-frame"
          style={{ height }}
          onEscape={onClose}
          onMessage={(message) => {
            if (message.type === 'brxsys-environment:created') onCreated(message.name)
            else if (message.type === 'brxsys-environment:cancel') onClose()
            else if (message.type === 'brxsys-environment:resize') {
              setHeight(Math.min(Math.max(Math.ceil(message.height), 80), MAX_HEIGHT))
            }
          }}
        />
      )}
    </Modal>
  )
}
