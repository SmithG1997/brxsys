import { Banner, Button, Checkbox, Field, Input, Select, Stack, Textarea } from '@brxsys/ui-kit'
import { Play } from '@brxsys/ui-kit/icons'
import { useState, type FormEvent } from 'react'
import { api, errorMessage, type Run, type Script } from './api'
import { runHref } from './hooks'
import { collect, formFields, initialValues, parseParams, typeOf, type FormField } from './params'

function ParamField({
  field,
  value,
  error,
  onChange,
}: {
  field: FormField
  value: string | boolean
  error?: string
  /** `badInput`: a number field holds text the browser can't read as a number (e.g. `1e999`), so its value is empty. */
  onChange: (value: string | boolean, badInput?: boolean) => void
}) {
  const label = (
    <>
      {field.schema.title ?? field.key}
      {field.required && <span className="required"> *</span>}
    </>
  )
  const hint = typeof field.schema.description === 'string' ? field.schema.description : undefined
  if (field.kind === 'boolean') {
    return (
      <Checkbox
        label={label}
        description={hint}
        checked={value === true}
        onChange={(event) => onChange(event.currentTarget.checked)}
      />
    )
  }
  const text = typeof value === 'string' ? value : ''
  let control
  switch (field.kind) {
    case 'enum':
      control = (
        <Select value={text} onChange={(event) => onChange(event.currentTarget.value)} aria-invalid={!!error || undefined}>
          {(!field.required || text === '') && <option value="">—</option>}
          {(field.schema.enum ?? []).map((option) => {
            const json = JSON.stringify(option)
            return (
              <option key={json} value={json}>
                {typeof option === 'string' ? option : json}
              </option>
            )
          })}
        </Select>
      )
      break
    case 'json':
      control = (
        <Textarea
          className="mono"
          rows={3}
          value={text}
          placeholder={typeOf(field.schema) === 'array' ? '[]' : '{}'}
          spellCheck={false}
          aria-invalid={!!error || undefined}
          onChange={(event) => onChange(event.currentTarget.value)}
        />
      )
      break
    default:
      control = (
        <Input
          type={field.kind === 'string' ? 'text' : 'number'}
          step={field.kind === 'integer' ? 1 : 'any'}
          inputMode={field.kind === 'integer' ? 'numeric' : field.kind === 'number' ? 'decimal' : undefined}
          value={text}
          invalid={!!error}
          onChange={(event) => onChange(event.currentTarget.value, event.currentTarget.validity.badInput)}
        />
      )
  }
  return (
    <Field label={label} hint={field.kind === 'json' ? (hint ?? 'JSON') : hint} error={error}>
      {control}
    </Field>
  )
}

/** Starts a run of the script with params from a form built from its schema, then opens the run. */
export function RunForm({ script }: { script: Script }) {
  const fields = formFields(script.parameters)
  const [values, setValues] = useState(() => (fields ? initialValues(fields) : {}))
  const [json, setJson] = useState('{}')
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({})
  const [badInput, setBadInput] = useState<Record<string, boolean>>({})
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    setError(null)
    let params: unknown
    if (fields) {
      const result = collect(fields, values)
      const errors = 'errors' in result ? { ...result.errors } : {}
      for (const field of fields) if (badInput[field.key]) errors[field.key] = 'Must be a number in range.'
      if ('errors' in result || Object.keys(errors).length > 0) {
        setFieldErrors(errors)
        return
      }
      params = result.params
    } else {
      const result = parseParams(json)
      if ('error' in result) {
        setError(result.error)
        return
      }
      params = result.params
    }
    setFieldErrors({})
    setBusy(true)
    try {
      const run = await api<Run>(`scripts/${encodeURIComponent(script.name)}/runs`, { method: 'POST', body: { params } })
      window.location.hash = runHref(run.id)
    } catch (error) {
      setError(errorMessage(error))
      setBusy(false)
    }
  }

  return (
    <form onSubmit={submit} noValidate>
      <Stack gap={4}>
        {fields ? (
          fields.map((field) => (
            <ParamField
              key={field.key}
              field={field}
              value={values[field.key]}
              error={fieldErrors[field.key]}
              onChange={(value, bad) => {
                setValues((current) => ({ ...current, [field.key]: value }))
                setBadInput((current) => ({ ...current, [field.key]: bad === true }))
              }}
            />
          ))
        ) : (
          <Field
            label="Params"
            hint={script.parameters ? 'A JSON object, checked against the script’s schema.' : 'A JSON object; the script has no schema for it.'}
          >
            <Textarea
              className="mono"
              rows={4}
              value={json}
              spellCheck={false}
              onChange={(event) => setJson(event.currentTarget.value)}
            />
          </Field>
        )}
        {error && <Banner title="The run wasn't started">{error}</Banner>}
        <div>
          <Button type="submit" variant="primary" icon={<Play />} loading={busy} disabled={!!script.error}>
            Run
          </Button>
        </div>
      </Stack>
    </form>
  )
}
