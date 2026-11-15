import { Banner, Card, Code, CodeBlock, EmptyState, formatTimeAgo, List, ListItem, Pill } from '@brxsys/ui-kit'
import { ChevronRight, FileCode } from '@brxsys/ui-kit/icons'
import { api, formatTime, formatTimeUntil, isLive, type Script } from './api'
import { scriptHref, useResource } from './hooks'
import { StatusPill } from './RunsTable'

const EXAMPLE = `description: Says hello
image: python:3.12-slim
command: [python, main.py]
parameters:
  type: object
  properties:
    name: {type: string, default: world}
`

/** How to make a script, for the empty state. */
export function NoScripts() {
  return (
    <EmptyState
      icon={<FileCode />}
      title="No scripts yet"
      description={
        <>
          A script is a folder in the shared folder, <Code>/shared/scripts/&lt;name&gt;/</Code>, with a{' '}
          <Code>script.yml</Code> saying how to run it. Ask the agent to write one, or add it by hand, e.g.{' '}
          <Code>/shared/scripts/hello/script.yml</Code>, next to a <Code>main.py</Code> that reads its params as JSON
          from <Code>SCRIPT_PARAMS</Code>:
        </>
      }
      action={<CodeBlock className="example">{EXAMPLE}</CodeBlock>}
    />
  )
}

/** The scripts tab: every script with its last run and next scheduled time. */
export function ScriptsPage() {
  const scripts = useResource('scripts', () => api<Script[]>('scripts'), (list) =>
    list.some((script) => script.last_run && isLive(script.last_run.status)) ? 2000 : 15_000,
  )
  return (
    <>
      {scripts.error && <Banner title={scripts.error} />}
      {scripts.data && scripts.data.length === 0 && (
        <Card>
          <NoScripts />
        </Card>
      )}
      {scripts.data && scripts.data.length > 0 && (
        <Card className="scripts-card">
          <List>
            {scripts.data.map((script) => (
              <ListItem
                key={script.name}
                className="link-row"
                title={
                  <a href={scriptHref(script.name)} className="script-name row-link">
                    {script.name}
                  </a>
                }
                description={
                  script.error ? (
                    <span className="script-error">
                      <Pill tone="rose">Broken script.yml</Pill> {script.error}
                    </span>
                  ) : (
                    script.description
                  )
                }
                meta={
                  <span className="script-meta">
                    {script.last_run ? (
                      <span title={formatTime(script.last_run.created_at)}>
                        <StatusPill status={script.last_run.status} />{' '}
                        {formatTimeAgo(script.last_run.ended_at ?? script.last_run.created_at)}
                      </span>
                    ) : (
                      <span>Never run</span>
                    )}
                    {script.next_run_at && (
                      <span title={formatTime(script.next_run_at)}>Next {formatTimeUntil(script.next_run_at)}</span>
                    )}
                  </span>
                }
                actions={<ChevronRight aria-hidden className="row-chevron" />}
              />
            ))}
          </List>
        </Card>
      )}
    </>
  )
}
