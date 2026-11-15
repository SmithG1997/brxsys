// The run form's fields from a script's parameters schema, and the params from them.

import { errorMessage, type Schema } from './api'

export type Kind = 'string' | 'number' | 'integer' | 'boolean' | 'enum' | 'json'

/** A field of the form: one property of the params object. */
export type FormField = { key: string; schema: Schema; kind: Kind; required: boolean }

/** Whether JSON.parse gave a number JSON can't carry (e.g. `1e999` is Infinity, sent as `null`). */
function hasNonFinite(value: unknown): boolean {
  if (typeof value === 'number') return !Number.isFinite(value)
  if (Array.isArray(value)) return value.some(hasNonFinite)
  if (value && typeof value === 'object') return Object.values(value).some(hasNonFinite)
  return false
}

const TOO_BIG = 'A number is too big for JSON.'

/** The schema's type, leaving out `null` (as in `["string", "null"]`). */
export function typeOf(schema: Schema): string | undefined {
  if (Array.isArray(schema.type)) return schema.type.find((type) => type !== 'null')
  return schema.type
}

function kindOf(schema: Schema): Kind {
  if (Array.isArray(schema.enum) && schema.enum.length > 0) return 'enum'
  const type = typeOf(schema)
  if (type === 'string' || type === 'number' || type === 'integer' || type === 'boolean') return type
  return 'json'
}

/** The form's fields, or `null` when the schema has no properties to make fields of. */
export function formFields(schema: Schema | undefined): FormField[] | null {
  if (!schema || typeOf(schema) !== 'object' || !schema.properties) return null
  const properties = Object.entries(schema.properties).filter(
    ([, property]) => property && typeof property === 'object',
  )
  if (properties.length === 0) return null
  const required = new Set(Array.isArray(schema.required) ? schema.required : [])
  return properties.map(([key, property]) => ({ key, schema: property, kind: kindOf(property), required: required.has(key) }))
}

/** The fields' starting values: their defaults. Booleans are booleans, the rest text. */
export function initialValues(fields: FormField[]): Record<string, string | boolean> {
  const values: Record<string, string | boolean> = {}
  for (const field of fields) {
    const value = field.schema.default
    if (field.kind === 'boolean') values[field.key] = value === true
    else if (value === undefined) values[field.key] = ''
    else if (field.kind === 'enum') values[field.key] = JSON.stringify(value)
    else if (field.kind === 'json') values[field.key] = JSON.stringify(value, null, 2)
    else values[field.key] = String(value)
  }
  return values
}

/** The params object from the fields, or the errors of the fields that don't parse. */
export function collect(
  fields: FormField[],
  values: Record<string, string | boolean>,
): { params: Record<string, unknown> } | { errors: Record<string, string> } {
  const params: Record<string, unknown> = {}
  const errors: Record<string, string> = {}
  for (const field of fields) {
    const value = values[field.key]
    if (field.kind === 'boolean') {
      params[field.key] = value === true
      continue
    }
    const text = typeof value === 'string' ? value : ''
    // Left empty: not sent, so the API says when it's required.
    if (text.trim() === '' && field.kind !== 'string') continue
    if (text === '' && !field.required) continue
    switch (field.kind) {
      case 'string':
        params[field.key] = text
        break
      case 'number':
      case 'integer': {
        const number = Number(text.trim())
        if (Number.isNaN(number)) errors[field.key] = 'Must be a number.'
        else if (!Number.isFinite(number)) errors[field.key] = 'The number is too big.'
        else params[field.key] = number
        break
      }
      case 'enum':
      case 'json':
        try {
          const value: unknown = JSON.parse(text)
          if (hasNonFinite(value)) errors[field.key] = TOO_BIG
          else params[field.key] = value
        } catch {
          errors[field.key] = 'Must be valid JSON.'
        }
        break
    }
  }
  return Object.keys(errors).length > 0 ? { errors } : { params }
}

/** Parses the params textarea: a JSON object, or empty for `{}`. */
export function parseParams(text: string): { params: Record<string, unknown> } | { error: string } {
  if (text.trim() === '') return { params: {} }
  let params: unknown
  try {
    params = JSON.parse(text)
  } catch (error) {
    return { error: `Params must be JSON: ${errorMessage(error)}` }
  }
  // The API takes `null` or a non-object as no params; say so rather than run without them.
  if (!params || typeof params !== 'object' || Array.isArray(params)) {
    return { error: 'Params must be a JSON object, e.g. {"name": "world"}.' }
  }
  if (hasNonFinite(params)) return { error: `Params: ${TOO_BIG}` }
  return { params: params as Record<string, unknown> }
}

/** The fields' starting params, for a JSON textarea elsewhere (e.g. a new schedule). */
export function defaultParams(schema: Schema | undefined): string {
  const fields = formFields(schema)
  if (!fields) return '{}'
  const result = collect(fields, initialValues(fields))
  return 'params' in result ? JSON.stringify(result.params, null, 2) : '{}'
}
