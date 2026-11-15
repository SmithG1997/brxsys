import { Banner, Card, Code, EmptyState, List, ListItem, PageHeader, Container } from '@brxsys/ui-kit'
import { useEffect, useState, useSyncExternalStore } from 'react'
import { session } from './session'

/** A script as `GET api/scripts` lists it: either runnable, or with what's wrong with it. */
type Script = {
  name: string
  description?: string
  image?: string
  build?: string
  error?: string
}

/** A stub until the scripts page has its own UI: lists the scripts in /shared/scripts. */
export default function App() {
  const state = useSyncExternalStore(session.subscribe, session.getState)
  const token = state.status === 'ready' ? state.grant.token : null
  const [scripts, setScripts] = useState<Script[] | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    session
      .fetch('api/scripts')
      .then(async (res) => {
        if (!res.ok) throw new Error(`couldn't list the scripts (${res.status})`)
        return (await res.json()) as Script[]
      })
      .then((data) => !cancelled && setScripts(data))
      .catch((err: Error) => !cancelled && setError(err.message))
    return () => {
      cancelled = true
    }
  }, [token])

  return (
    <Container className="page">
      <PageHeader
        title="Scripts"
        description="Folders in /shared/scripts with a script.yml, each run in its own container."
      />
      {error && <Banner title={error} />}
      {scripts && scripts.length === 0 && (
        <EmptyState
          title="No scripts yet"
          description="Add a folder to /shared/scripts with a script.yml to make one."
        />
      )}
      {scripts && scripts.length > 0 && (
        <Card>
          <List>
            {scripts.map((script) => (
              <ListItem
                key={script.name}
                title={<Code className="script-name">{script.name}</Code>}
                description={script.error ?? script.description}
                meta={script.error ? 'broken script.yml' : (script.image ?? script.build)}
                muted={!!script.error}
              />
            ))}
          </List>
        </Card>
      )}
    </Container>
  )
}
