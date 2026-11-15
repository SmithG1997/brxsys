import {
  Banner,
  Breadcrumbs,
  Card,
  CardHeader,
  Code,
  CodeBlock,
  DescriptionList,
  EmptyState,
  formatBytes,
  PageHeader,
  Stack,
} from '@brxsys/ui-kit'
import { FileText, History } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { api, runsPoll, type FileView, type Listing, type Run, type Script } from './api'
import { useResource } from './hooks'
import { RunForm } from './RunForm'
import { RunsTable } from './RunsTable'
import { Schedules } from './Schedules'

const filesPath = (name: string) => `scripts/${encodeURIComponent(name)}/files`
const filePath = (name: string, path: string) =>
  `${filesPath(name)}/${path.split('/').map(encodeURIComponent).join('/')}`

/** One file of the folder, read-only. */
function FileContent({ script, path }: { script: string; path: string }) {
  const file = useResource(`file/${script}/${path}`, () => api<FileView>(filePath(script, path)))
  if (file.error) return <Banner title={file.error} />
  if (!file.data) return <p className="muted">Loading…</p>
  if (file.data.binary) return <p className="muted">{path} isn’t text ({formatBytes(file.data.size)}).</p>
  return (
    <>
      {file.data.truncated && (
        <Banner tone="peach" title={`Only the start of the file is shown (it's ${formatBytes(file.data.size)}).`} />
      )}
      <CodeBlock className="file-content" aria-label={`Contents of ${path}`} tabIndex={0}>
        {file.data.content || ' '}
      </CodeBlock>
    </>
  )
}

/** The folder's files, `script.yml` open at first. */
function Files({ script }: { script: Script }) {
  const listing = useResource(`files/${script.name}`, () => api<Listing>(filesPath(script.name)))
  const [open, setOpen] = useState('script.yml')
  const files = listing.data?.files ?? []
  const shown = files.some((file) => file.path === open) ? open : null
  return (
    <Card>
      <CardHeader
        title="Files"
        description={
          <>
            Read-only here. Edit them in the shared folder, <Code>/shared/scripts/{script.name}/</Code>: ask the agent, or
            change them by hand.
          </>
        }
      />
      {listing.error && <Banner title={listing.error} />}
      {listing.data && files.length === 0 && <EmptyState icon={<FileText />} title="The folder is empty" />}
      {files.length > 0 && (
        <Stack gap={3}>
          <ul className="file-list" aria-label="Files">
            {files.map((file) => (
              <li key={file.path}>
                <button
                  type="button"
                  className="file-button"
                  aria-pressed={file.path === shown}
                  onClick={() => setOpen(file.path)}
                >
                  <FileText aria-hidden />
                  <span className="file-path">{file.path}</span>
                  <span className="muted">{formatBytes(file.size)}</span>
                </button>
              </li>
            ))}
          </ul>
          {listing.data?.truncated && <p className="muted">Only the first {files.length} files are listed.</p>}
          {shown && <FileContent script={script.name} path={shown} />}
        </Stack>
      )}
    </Card>
  )
}

const commandText = (command: Script['command']) =>
  command === undefined ? '—' : typeof command === 'string' ? command : JSON.stringify(command)

/** A script: its definition and files, a run form, its runs and its schedules. */
export function ScriptPage({ name }: { name: string }) {
  const scripts = useResource('scripts', () => api<Script[]>('scripts'), () => 15_000)
  const runs = useResource(`runs/${name}`, () => api<Run[]>(`runs?script=${encodeURIComponent(name)}&limit=50`), runsPoll)
  const script = scripts.data?.find((script) => script.name === name)
  const crumbs = <Breadcrumbs items={[{ label: 'Scripts', href: '#/' }, { label: name }]} />

  if (scripts.data && !script) {
    return (
      <>
        <PageHeader breadcrumbs={crumbs} title={<span className="script-name">{name}</span>} />
        <Card>
          <EmptyState
            title="There's no such script"
            description={
              <>
                There's no folder <Code>/shared/scripts/{name}/</Code>.
              </>
            }
            action={<a href="#/">All scripts</a>}
          />
        </Card>
      </>
    )
  }

  return (
    <>
      <PageHeader
        breadcrumbs={crumbs}
        title={<span className="script-name">{name}</span>}
        description={script?.description}
      />
      {scripts.error && <Banner title={scripts.error} />}
      {script && (
        <div className="script-grid">
          <Stack gap={5} className="script-main">
            {script.error && (
              <Banner title="Its script.yml is broken, so it can't run">
                <span className="pre-wrap">{script.error}</span>
              </Banner>
            )}
            <Card>
              <CardHeader title="Run" description="Starts it now, as you, and opens the run." />
              <RunForm key={JSON.stringify(script.parameters ?? null)} script={script} />
            </Card>
            <Card>
              <CardHeader title="Runs" description="The latest 50, newest first." />
              {runs.error && <Banner title={runs.error} />}
              {runs.data && runs.data.length === 0 && (
                <EmptyState icon={<History />} title="No runs yet" description="Run it with the form above, or on a schedule." />
              )}
              {runs.data && runs.data.length > 0 && <RunsTable runs={runs.data} showScript={false} />}
            </Card>
            <Schedules script={script} />
          </Stack>
          <Stack gap={5} className="script-side">
            {!script.error && (
              <Card>
                <CardHeader title="script.yml" description="How it runs." />
                <DescriptionList
                  items={[
                    script.image
                      ? { label: 'Image', value: script.image, mono: true }
                      : { label: 'Build', value: script.build ?? '—', mono: true },
                    { label: 'Command', value: commandText(script.command), mono: true },
                    { label: 'Timeout', value: `${script.timeout_s ?? '—'} s` },
                    {
                      label: 'Parameters',
                      value: script.parameters ? 'A JSON Schema (see script.yml)' : 'Any JSON object',
                    },
                  ]}
                />
              </Card>
            )}
            <Files script={script} />
          </Stack>
        </div>
      )}
    </>
  )
}
