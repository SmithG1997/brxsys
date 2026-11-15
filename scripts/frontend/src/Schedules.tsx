import {
  Banner,
  Button,
  Card,
  CardHeader,
  Code,
  EmptyState,
  Field,
  IconButton,
  Input,
  List,
  ListItem,
  Modal,
  Stack,
  Textarea,
  Toggle,
  useToast,
} from '@brxsys/ui-kit'
import { CalendarClock, Pencil, Plus, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { api, errorMessage, formatTime, formatTimeUntil, type Schedule, type Script } from './api'
import { runHref, useResource } from './hooks'
import { defaultParams, parseParams } from './params'
import { StatusPill } from './RunsTable'

const localTimeZone = () => {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
  } catch {
    return 'UTC'
  }
}

/** When a schedule runs next, for people. */
function nextRun(schedule: Schedule) {
  if (!schedule.enabled) return 'Disabled'
  if (!schedule.next_run_at) return 'Never runs: the cron matches no date'
  return `Next ${formatTimeUntil(schedule.next_run_at)} (${formatTime(schedule.next_run_at)})`
}

type Draft = { cron: string; timezone: string; params: string; note: string; enabled: boolean }

/** The add / edit dialog. Saving checks the cron, time zone and params on the API. */
function ScheduleDialog({
  script,
  schedule,
  onClose,
  onSaved,
}: {
  script: Script
  /** The one to edit; none to add one. */
  schedule: Schedule | null
  onClose: () => void
  onSaved: (schedule: Schedule) => void
}) {
  const [draft, setDraft] = useState<Draft>(() =>
    schedule
      ? {
          cron: schedule.cron,
          timezone: schedule.timezone,
          params: JSON.stringify(schedule.params ?? {}, null, 2),
          note: schedule.note,
          enabled: schedule.enabled,
        }
      : { cron: '', timezone: localTimeZone(), params: defaultParams(script.parameters), note: '', enabled: true },
  )
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const set = (change: Partial<Draft>) => setDraft((current) => ({ ...current, ...change }))

  const save = async (event?: FormEvent) => {
    event?.preventDefault()
    if (busy) return
    const parsed = parseParams(draft.params)
    if ('error' in parsed) {
      setError(parsed.error)
      return
    }
    if (draft.cron.trim() === '') {
      setError('The cron expression is required, e.g. 0 3 * * * for every day at 3:00.')
      return
    }
    setError(null)
    setBusy(true)
    const body = {
      cron: draft.cron,
      timezone: draft.timezone.trim() || 'UTC',
      params: parsed.params,
      note: draft.note,
      enabled: draft.enabled,
    }
    try {
      const saved = schedule
        ? await api<Schedule>(`schedules/${schedule.id}`, { method: 'PATCH', body })
        : await api<Schedule>('schedules', { method: 'POST', body: { script: script.name, ...body } })
      onSaved(saved)
    } catch (error) {
      setError(errorMessage(error))
      setBusy(false)
    }
  }

  return (
    <Modal
      open
      onClose={() => !busy && onClose()}
      icon={<CalendarClock />}
      title={schedule ? 'Edit the schedule' : 'Add a schedule'}
      description={
        <>
          Runs <Code>{script.name}</Code> on a cron schedule, as you.
        </>
      }
      actions={
        <>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button variant="primary" loading={busy} onClick={() => void save()}>
            {schedule ? 'Save' : 'Add'}
          </Button>
        </>
      }
    >
      <form onSubmit={save} noValidate>
        <Stack gap={4}>
          <Field label="Cron" hint="Minute, hour, day of month, month, day of week: 0 3 * * * is every day at 3:00, */15 * * * * every quarter hour.">
            <Input mono value={draft.cron} placeholder="0 3 * * *" onChange={(event) => set({ cron: event.currentTarget.value })} />
          </Field>
          <Field label="Time zone" hint="An IANA name, e.g. Europe/Budapest or UTC.">
            <Input mono value={draft.timezone} onChange={(event) => set({ timezone: event.currentTarget.value })} />
          </Field>
          <Field label="Params" hint="A JSON object, checked against the script's schema.">
            <Textarea
              className="mono"
              rows={4}
              spellCheck={false}
              value={draft.params}
              onChange={(event) => set({ params: event.currentTarget.value })}
            />
          </Field>
          <Field label="Note">
            <Input value={draft.note} placeholder="What it's for" onChange={(event) => set({ note: event.currentTarget.value })} />
          </Field>
          <Toggle label="Enabled" checked={draft.enabled} onChange={(event) => set({ enabled: event.currentTarget.checked })} />
          {error && <Banner title="The schedule wasn't saved">{error}</Banner>}
          {/* Enter in a field submits. */}
          <button type="submit" hidden />
        </Stack>
      </form>
    </Modal>
  )
}

/** A script's schedules: add, edit, enable or disable, delete. */
export function Schedules({ script }: { script: Script }) {
  const toast = useToast()
  const schedules = useResource(`schedules/${script.name}`, () => api<Schedule[]>('schedules'), () => 30_000)
  const mine = schedules.data?.filter((schedule) => schedule.script === script.name) ?? null
  const [editing, setEditing] = useState<Schedule | 'new' | null>(null)
  // The dialog is unmounted while it's open, so the browser doesn't give the focus back to the
  // button that opened it: do that once it's gone.
  const opener = useRef<HTMLElement | null>(null)
  const edit = (target: Schedule | 'new') => {
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    setEditing(target)
  }
  useEffect(() => {
    if (editing !== null || !opener.current) return
    if (opener.current.isConnected) opener.current.focus()
    opener.current = null
  }, [editing])
  const [deleting, setDeleting] = useState<Schedule | null>(null)
  const [busy, setBusy] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)

  const toggle = async (schedule: Schedule, enabled: boolean) => {
    setBusy(schedule.id)
    setError(null)
    try {
      await api<Schedule>(`schedules/${schedule.id}`, { method: 'PATCH', body: { enabled } })
      schedules.reload()
    } catch (error) {
      setError(errorMessage(error))
    } finally {
      setBusy(null)
    }
  }

  const remove = async (schedule: Schedule) => {
    setBusy(schedule.id)
    setError(null)
    try {
      await api(`schedules/${schedule.id}`, { method: 'DELETE' })
      setDeleting(null)
      schedules.reload()
      toast({ message: 'The schedule was deleted.' })
    } catch (error) {
      setDeleting(null)
      setError(errorMessage(error))
    } finally {
      setBusy(null)
    }
  }

  return (
    <Card>
      <CardHeader
        title="Schedules"
        description="Runs on a cron schedule. A time is skipped while the last run still goes on."
        actions={
          <Button size="sm" icon={<Plus />} onClick={() => edit('new')} disabled={!!script.error}>
            Add
          </Button>
        }
      />
      {(error ?? schedules.error) && <Banner title={error ?? schedules.error} />}
      {mine && mine.length === 0 && (
        <EmptyState
          icon={<CalendarClock />}
          title="No schedules"
          description={script.error ? 'Fix the script.yml to schedule it.' : 'Add one to run the script at set times.'}
        />
      )}
      {mine && mine.length > 0 && (
        <List>
          {mine.map((schedule) => (
            <ListItem
              key={schedule.id}
              muted={!schedule.enabled}
              className="schedule-row"
              title={
                <span className="schedule-title">
                  <Code>{schedule.cron}</Code> <span className="muted">{schedule.timezone}</span>
                  {schedule.note && <span className="schedule-note">{schedule.note}</span>}
                </span>
              }
              description={
                <span className="schedule-detail">
                  <span>{nextRun(schedule)}</span>
                  {schedule.last_run && (
                    <a href={runHref(schedule.last_run.id)} className="schedule-last">
                      Last run <StatusPill status={schedule.last_run.status} />
                    </a>
                  )}
                  {Object.keys((schedule.params as object | null) ?? {}).length > 0 && (
                    <Code className="schedule-params">{JSON.stringify(schedule.params)}</Code>
                  )}
                </span>
              }
              actions={
                <>
                  <Toggle
                    aria-label={schedule.enabled ? 'Disable the schedule' : 'Enable the schedule'}
                    checked={schedule.enabled}
                    disabled={busy === schedule.id}
                    onChange={(event) => void toggle(schedule, event.currentTarget.checked)}
                  />
                  <IconButton size="sm" variant="ghost" label="Edit the schedule" icon={<Pencil />} onClick={() => edit(schedule)} />
                  <IconButton
                    size="sm"
                    variant="ghost"
                    label="Delete the schedule"
                    icon={<Trash2 />}
                    onClick={() => setDeleting(schedule)}
                  />
                </>
              }
            />
          ))}
        </List>
      )}
      {editing && (
        <ScheduleDialog
          script={script}
          schedule={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={(saved) => {
            setEditing(null)
            schedules.reload()
            toast({
              message: !saved.enabled
                ? 'Saved. It is disabled, so it doesn’t run.'
                : saved.next_run_at
                  ? `Saved. It runs next ${formatTimeUntil(saved.next_run_at)}, ${formatTime(saved.next_run_at)}.`
                  : 'Saved, but the cron never matches a date, so it doesn’t run.',
            })
          }}
        />
      )}
      <Modal
        open={deleting !== null}
        onClose={() => busy === null && setDeleting(null)}
        icon={<Trash2 />}
        tone="rose"
        title="Delete the schedule?"
        description={
          deleting && (
            <>
              <Code>{deleting.cron}</Code> won’t run <Code>{script.name}</Code> any more. Its runs stay.
            </>
          )
        }
        actions={
          <>
            <Button onClick={() => setDeleting(null)} disabled={busy !== null}>
              Cancel
            </Button>
            <Button variant="danger" loading={busy !== null} onClick={() => deleting && void remove(deleting)}>
              Delete
            </Button>
          </>
        }
      />
    </Card>
  )
}
