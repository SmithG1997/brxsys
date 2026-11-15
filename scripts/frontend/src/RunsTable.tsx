import { Banner, Card, CardHeader, EmptyState, Pill, Table } from '@brxsys/ui-kit'
import { History } from '@brxsys/ui-kit/icons'
import { api, formatDuration, formatTime, isLive, runsPoll, sourceLabel, STATUS_LABEL, STATUS_TONE, type Run, type RunStatus } from './api'
import { runHref, scriptHref, useNow, useResource } from './hooks'

export function StatusPill({ status }: { status: RunStatus }) {
  return (
    <Pill tone={STATUS_TONE[status]} dot>
      {STATUS_LABEL[status]}
    </Pill>
  )
}

/** Runs, newest first: status, source, who, started, duration. */
export function RunsTable({ runs, showScript }: { runs: Run[]; showScript: boolean }) {
  const now = useNow(runs.some((run) => isLive(run.status)))
  return (
    <Table className="runs-table">
      <thead>
        <tr>
          <th>Run</th>
          {showScript && <th>Script</th>}
          <th>Status</th>
          <th>Source</th>
          <th>Who</th>
          <th>Started</th>
          <th className="bx-table-end">Duration</th>
        </tr>
      </thead>
      <tbody>
        {runs.map((run) => (
          <tr key={run.id}>
            <td className="bx-table-strong">
              <a href={runHref(run.id)}>#{run.id}</a>
            </td>
            {showScript && (
              <td>
                <a href={scriptHref(run.script)} className="script-name">
                  {run.script}
                </a>
              </td>
            )}
            <td>
              <StatusPill status={run.status} />
            </td>
            <td>{sourceLabel(run)}</td>
            <td>{run.username}</td>
            <td className="nowrap">{formatTime(run.started_at ?? run.created_at)}</td>
            <td className="bx-table-end nowrap">{formatDuration(run.started_at, run.ended_at, now)}</td>
          </tr>
        ))}
      </tbody>
    </Table>
  )
}

/** The Runs tab: the latest runs of every script. */
export function RunsPage() {
  const runs = useResource('runs', () => api<Run[]>('runs?limit=100'), runsPoll)
  return (
    <Card>
      <CardHeader title="Runs" description="The latest 100 runs of every script, newest first." />
      {runs.error && <Banner title={runs.error} />}
      {runs.data && runs.data.length === 0 && (
        <EmptyState
          icon={<History />}
          title="No runs yet"
          description="Runs show up here when a script is started by hand, by a schedule, by the agent or by the kanban."
        />
      )}
      {runs.data && runs.data.length > 0 && <RunsTable runs={runs.data} showScript />}
    </Card>
  )
}
