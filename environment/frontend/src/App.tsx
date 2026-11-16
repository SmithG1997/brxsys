import { EmptyState } from '@brxsys/ui-kit'
import { MapPinOff } from '@brxsys/ui-kit/icons'
import { EnvironmentPage } from './EnvironmentPage'
import { EnvironmentsPage } from './EnvironmentsPage'
import { useRoute } from './router'

/**
 * - `/`: the environments, of every provider;
 * - `/environments/<name>[?provider=<package>]`: an environment, as a page of its own.
 */
export default function App() {
  const route = useRoute()
  const [path, query = ''] = route.split('?', 2)
  if (path === '/' || path === '') return <EnvironmentsPage />
  const environment = /^\/environments\/([a-z][a-z0-9-]*)\/?$/.exec(path)
  if (environment) {
    const provider = new URLSearchParams(query).get('provider')
    // Keyed, so another environment starts fresh.
    return <EnvironmentPage key={route} name={environment[1]} provider={provider} />
  }
  return <EmptyState className="not-found" icon={<MapPinOff />} title="Nothing here" />
}
