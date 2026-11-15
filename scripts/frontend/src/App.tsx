import { Container, Nav, PageHeader, ToastProvider } from '@brxsys/ui-kit'
import { FileCode, History } from '@brxsys/ui-kit/icons'
import { useEffect } from 'react'
import { useRoute } from './hooks'
import { RunPage } from './RunPage'
import { RunsPage } from './RunsTable'
import { ScriptPage } from './ScriptPage'
import { ScriptsPage } from './ScriptsPage'

/** The tabs over the two lists. */
function Tabs({ current }: { current: 'scripts' | 'runs' }) {
  return (
    <Nav aria-label="Scripts and runs" className="tabs">
      <a href="#/" className="bx-nav-item" aria-current={current === 'scripts' ? 'page' : undefined}>
        <FileCode aria-hidden />
        Scripts
      </a>
      <a href="#/runs" className="bx-nav-item" aria-current={current === 'runs' ? 'page' : undefined}>
        <History aria-hidden />
        Runs
      </a>
    </Nav>
  )
}

/** The scripts page: the scripts and every run, a script, a run. */
export default function App() {
  const route = useRoute()
  const key = route.page === 'script' ? `script/${route.name}` : route.page === 'run' ? `run/${route.id}` : route.page

  // A new view starts at its top.
  useEffect(() => {
    window.scrollTo(0, 0)
  }, [key])

  return (
    <ToastProvider>
      <Container className="page">
        {(route.page === 'scripts' || route.page === 'runs') && (
          <>
            <PageHeader
              title="Scripts"
              description="Folders in /shared/scripts with a script.yml, each run in its own container."
            />
            <Tabs current={route.page} />
            {route.page === 'scripts' ? <ScriptsPage /> : <RunsPage />}
          </>
        )}
        {route.page === 'script' && <ScriptPage key={key} name={route.name} />}
        {route.page === 'run' && <RunPage key={key} id={route.id} />}
      </Container>
    </ToastProvider>
  )
}
