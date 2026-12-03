import { EmptyState } from '@brxsys/ui-kit'
import { MapPinOff } from '@brxsys/ui-kit/icons'
import { useRoute } from './router'
import { CreateForm } from './machines/CreateForm'
import { MachinePage, type MachineTab } from './machines/MachinePage'

/**
 * - `/create`: the form that adds a machine, in the environment core's *New environment* modal;
 * - `/environments/<name>[/terminal]`: a machine's page, in the core's page for it.
 */
export default function App() {
  const route = useRoute()
  if (route === '/create' || route === '/create/') return <CreateForm />
  const machine = /^\/environments\/([a-z][a-z0-9-]*)(?:\/(terminal))?\/?$/.exec(route)
  if (machine) {
    // Keyed by name, so another machine starts fresh.
    return (
      <MachinePage
        key={machine[1]}
        name={machine[1]}
        tab={(machine[2] as MachineTab | undefined) ?? 'overview'}
      />
    )
  }
  return <EmptyState className="not-found" icon={<MapPinOff />} title="Nothing here" />
}
