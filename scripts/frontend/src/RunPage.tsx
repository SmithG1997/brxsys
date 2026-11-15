import { Banner, Breadcrumbs, Button, Card, CardHeader, Code, DescriptionList, EmptyState, PageHeader, Stack } from '@brxsys/ui-kit'
import { Square } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useRef, useState } from 'react'
import { api, ApiError, errorMessage, formatDuration, formatTime, isLive, sourceLabel, type Run } from './api'
import { scriptHref, useNow, useResource } from './hooks'
import { StatusPill } from './RunsTable'

/** How close to the end (px) still counts as "at the bottom", so the log follows new output. */
const BOTTOM_SLACK = 24

/** The run's output: follows new output while scrolled to the bottom. */
function Log({ run }: { run: Run }) {
  const ref = useRef<HTMLPreElement>(null)
  const atBottom = useRef(true)
  const output = run.output ?? ''

  useLayoutEffect(() => {
    const log = ref.current
    if (log && atBottom.current) log.scrollTop = log.scrollHeight
  }, [output])

  return (
    <pre
      ref={ref}
      className="bx-code-block run-log"
      tabIndex={0}
      aria-label="Output"
      aria-live="off"
      onScroll={(event) => {
        const log = event.currentTarget
        atBottom.current = log.scrollHeight - log.scrollTop - log.clientHeight <= BOTTOM_SLACK
      }}
    >
      {output || <span className="bx-code-muted">{isLive(run.status) ? 'Waiting for output…' : 'No output.'}</span>}
    </pre>
  )
}

/** A run: its status and details, the output live while it goes on, and Stop. */
export function RunPage({ id }: { id: number }) {
  const run = useResource(`run/${id}`, () => api<Run>(`runs/${id}`), (run) => (isLive(run.status) ? 1000 : null))
  const [stopping, setStopping] = useState(false)
  const [stopError, setStopError] = useState<string | null>(null)
  /** Stop came too late: the run had ended meanwhile (e.g. stopped in another tab). */
  const [stopLate, setStopLate] = useState(false)
  const live = run.data ? isLive(run.data.status) : false
  const now = useNow(live)
  const crumbs = (
    <Breadcrumbs
      items={[
        { label: 'Runs', href: '#/runs' },
        ...(run.data ? [{ label: run.data.script, href: scriptHref(run.data.script) }] : []),
        { label: `#${id}` },
      ]}
    />
  )

  const stop = async () => {
    setStopping(true)
    setStopError(null)
    setStopLate(false)
    try {
      await api<Run>(`runs/${id}/stop`, { method: 'POST' })
    } catch (error) {
      // 409: it ended meanwhile; the reload shows how.
      if (error instanceof ApiError && error.status === 409) setStopLate(true)
      else setStopError(errorMessage(error))
    } finally {
      setStopping(false)
      run.reload()
    }
  }

  if (!run.data) {
    return (
      <>
        <PageHeader breadcrumbs={crumbs} title={`Run #${id}`} />
        {run.error ? (
          <Card>
            <EmptyState title="Couldn't show the run" description={run.error} action={<a href="#/runs">All runs</a>} />
          </Card>
        ) : (
          <p className="muted">Loading…</p>
        )}
      </>
    )
  }

  const data = run.data
  return (
    <>
      <PageHeader
        breadcrumbs={crumbs}
        title={
          <span className="run-title">
            Run #{data.id} <StatusPill status={data.status} />
          </span>
        }
        description={
          <>
            of <a href={scriptHref(data.script)} className="script-name">{data.script}</a>
          </>
        }
        actions={
          live && (
            <Button variant="soft-danger" icon={<Square />} loading={stopping} onClick={() => void stop()}>
              Stop
            </Button>
          )
        }
      />
      <Stack gap={5}>
        {run.error && <Banner tone="peach" title={`Couldn't refresh: ${run.error}`} />}
        {stopError && <Banner title={`Couldn't stop it: ${stopError}`} />}
        {stopLate && <Banner tone="peach" title="The run had already ended, so there was nothing to stop." />}
        {data.error && <Banner title={data.error} tone={data.status === 'stopped' ? 'peach' : 'rose'} />}
        <Card>
          <CardHeader
            title="Output"
            description={live ? 'Live: updates every second.' : undefined}
            aside={data.output_truncated ? 'The start was cut off: the last 1 MB is kept.' : undefined}
          />
          <Log run={data} />
        </Card>
        <Card>
          <CardHeader title="Details" />
          <DescriptionList
            items={[
              { label: 'Status', value: <StatusPill status={data.status} /> },
              { label: 'Exit code', value: data.exit_code ?? '—', mono: true },
              { label: 'Source', value: sourceLabel(data) },
              { label: 'Who', value: data.username },
              { label: 'Queued', value: formatTime(data.created_at) },
              { label: 'Started', value: formatTime(data.started_at) },
              { label: 'Ended', value: formatTime(data.ended_at) },
              { label: 'Duration', value: formatDuration(data.started_at, data.ended_at, now) },
              {
                label: 'Params',
                value: <Code className="params">{JSON.stringify(data.params)}</Code>,
              },
            ]}
          />
        </Card>
      </Stack>
    </>
  )
}
