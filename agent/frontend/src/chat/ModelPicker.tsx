import { Pill } from '@brxsys/ui-kit'
import type { Effort, ModelChoice, Provider } from '../api'
import { Dropdown } from './Dropdown'
import { EFFORT_LABELS, withEffort } from './models'

export type ModelPickerProps = {
  providers: Provider[]
  choice: ModelChoice
  onChoose: (choice: ModelChoice) => void
}

/** The session's provider, model and effort, for the composer's settings bar. */
export function ModelPicker({ providers, choice, onChoose }: ModelPickerProps) {
  const provider = providers.find((provider) => provider.id === choice.provider)
  const model = provider?.models.find((model) => model.id === choice.model)
  if (!provider || !model) return null

  return (
    <>
      <Dropdown
        label="Provider"
        value={provider.id}
        options={providers.map((provider) => ({
          value: provider.id,
          label: provider.name,
          extra: provider.dev && <Pill tone="blue">Dev</Pill>,
        }))}
        onChange={(id) => {
          // Another provider starts with its first model, keeping the effort where it can.
          const next = providers.find((provider) => provider.id === id)
          if (next?.models[0]) onChoose(withEffort(next.id, next.models[0], choice.effort))
        }}
      />
      <Dropdown
        label="Model"
        value={model.id}
        options={provider.models.map((model) => ({
          value: model.id,
          label: model.name,
          title: model.hint,
        }))}
        onChange={(id) => {
          const next = provider.models.find((model) => model.id === id)
          if (next) onChoose(withEffort(provider.id, next, choice.effort))
        }}
      />
      {choice.effort && model.efforts.length > 0 && (
        <Dropdown<Effort>
          label="Effort"
          value={choice.effort}
          options={model.efforts.map((effort) => ({ value: effort, label: EFFORT_LABELS[effort] }))}
          onChange={(effort) => onChoose({ ...choice, effort })}
        />
      )}
    </>
  )
}
