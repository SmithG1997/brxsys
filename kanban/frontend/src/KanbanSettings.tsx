import { Button, Card, CardHeader, cx, EmptyState, Field, Input, Modal, useToast } from '@brxsys/ui-kit'
import { Bot, LockKeyhole, Settings as SettingsIcon, type LucideIcon } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState, useSyncExternalStore } from 'react'
import { api, watch, type AgentLimits, type Settings } from './api'
import { Page } from './BoardSettings'
import { session } from './session'

/** The pages of the kanban's settings, in the menu's order. */
const SECTIONS = [{ id: 'agents', label: 'Agents', icon: Bot }] as const satisfies readonly {
  id: string
  label: string
  icon: LucideIcon
}[]

type Section = (typeof SECTIONS)[number]['id']

/** The highest limit the backend takes. */
const MAX_LIMIT = 100

type Props = {
  open: boolean
  /** Bumped when someone changed the settings, to load them again. */
  version: number
  onClose: () => void
}

/** Settings for every board: a menu of pages on the left, like a board's settings. */
export function KanbanSettings({ open, version, onClose }: Props) {
  const [section, setSection] = useState<Section>('agents')
  const { settings, save } = useSettings(open, version)

  return (
    <Modal
      open={open}
      onClose={onClose}
      className="settings-modal"
      icon={<SettingsIcon />}
      title="Kanban settings"
      description="For every board"
      actions={
        <Button variant="primary" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="settings-split">
        <nav className="settings-nav" aria-label="Settings pages">
          {SECTIONS.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              className={cx('settings-nav-item', section === id && 'settings-nav-item--on')}
              aria-current={section === id ? 'page' : undefined}
              onClick={() => setSection(id)}
            >
              <Icon aria-hidden />
              {label}
            </button>
          ))}
        </nav>
        <div className="settings-page">{section === 'agents' && settings && <Agents settings={settings} save={save} />}</div>
      </div>
    </Modal>
  )
}

type Save = (changes: Partial<AgentLimits>) => Promise<boolean>

const AGENTS_DESCRIPTION =
  'How many agent sessions automations may run at once. A step that would go over any limit waits until a session ends. Leave a field empty for no limit.'

function Agents({ settings, save }: { settings: Settings; save: Save }) {
  return (
    <Page title="Agents" description={AGENTS_DESCRIPTION}>
      <LimitsForm settings={settings} save={save} />
    </Page>
  )
}

/** The settings page the system shows in the kanban's settings (`/settings`), live like the boards. */
export function SettingsPage() {
  const state = useSyncExternalStore(session.subscribe, session.getState)
  const anonymous = state.status === 'anonymous'
  const [version, setVersion] = useState(0)

  useEffect(() => {
    if (anonymous) return
    const abort = new AbortController()
    void watch(
      (message) => {
        if (message.type !== 'event' || message.event.kind.startsWith('settings.')) setVersion((v) => v + 1)
      },
      () => {},
      abort.signal,
    )
    return () => abort.abort()
  }, [anonymous])

  const { settings, save } = useSettings(!anonymous, version)

  if (anonymous) {
    return (
      <main className="page-message">
        <EmptyState icon={<LockKeyhole />} title="Open the settings in brxsys" description="They need to know who you are, which the system tells them." />
      </main>
    )
  }
  return (
    <div className="system-settings">
      <Card>
        <CardHeader title="Agents" description={AGENTS_DESCRIPTION} />
        {settings && <LimitsForm settings={settings} save={save} />}
      </Card>
    </div>
  )
}

/** Loads the settings while `active`, again when `version` changes, and saves changes to them. */
function useSettings(active: boolean, version: number) {
  const toast = useToast()
  const [settings, setSettings] = useState<Settings | null>(null)

  useEffect(() => {
    if (!active) return
    let current = true
    api
      .settings()
      .then((loaded) => current && setSettings(loaded))
      .catch((err: unknown) => current && toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) }))
    return () => {
      current = false
    }
  }, [active, version, toast])

  const save = useCallback<Save>(
    async (changes) => {
      try {
        setSettings(await api.updateSettings(changes))
        return true
      } catch (err) {
        toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })
        return false
      }
    },
    [toast],
  )
  return { settings, save }
}

function LimitsForm({ settings, save }: { settings: Settings; save: Save }) {
  const total = settings.max_agents
  const above = (limit: number | null) => limit !== null && total !== null && limit > total
  return (
    <div className="settings-form limit-fields">
      <LimitField
        label="In total"
        hint="Across all boards."
        value={total}
        onSave={(value) => save({ max_agents: value })}
      />
      <LimitField
        label="Per board"
        hint="How many tasks of one board automations work on at once; the others wait until one is done."
        unit={['task', 'tasks']}
        value={settings.max_agents_per_board}
        onSave={(value) => save({ max_agents_per_board: value })}
      />
      <LimitField
        label="Per task"
        hint={
          above(settings.max_agents_per_task)
            ? `The total limit of ${total} comes first.`
            : 'For one task, e.g. the first steps of its pipeline running side by side.'
        }
        value={settings.max_agents_per_task}
        onSave={(value) => save({ max_agents_per_task: value })}
      />
    </div>
  )
}

/** A limit, saved when the field is left (or on Enter); empty is no limit. */
function LimitField({
  label,
  hint,
  unit = ['agent', 'agents'],
  value,
  onSave,
}: {
  label: string
  hint: string
  /** What the limit counts, singular and plural, shown after the number. */
  unit?: readonly [string, string]
  value: number | null
  onSave: (value: number | null) => Promise<boolean>
}) {
  const shown = value === null ? '' : String(value)
  const [draft, setDraft] = useState(shown)
  useEffect(() => setDraft(shown), [shown])

  const trimmed = draft.trim()
  const parsed = trimmed === '' ? null : Number(trimmed)
  const valid = parsed === null || (Number.isInteger(parsed) && parsed >= 1 && parsed <= MAX_LIMIT)

  const commit = () => {
    if (!valid) return
    if (parsed === value) setDraft(shown)
    else void onSave(parsed).then((ok) => ok || setDraft(shown))
  }

  return (
    <Field label={label} hint={hint} error={valid ? undefined : `A whole number from 1 to ${MAX_LIMIT}, or empty for no limit.`}>
      <Input
        type="number"
        aria-label={label}
        inputMode="numeric"
        min={1}
        max={MAX_LIMIT}
        step={1}
        placeholder="No limit"
        value={draft}
        invalid={!valid}
        trailing={trimmed === '' ? undefined : parsed === 1 ? unit[0] : unit[1]}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => event.key === 'Enter' && event.currentTarget.blur()}
      />
    </Field>
  )
}
