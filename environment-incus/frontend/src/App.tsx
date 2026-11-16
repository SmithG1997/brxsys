import { EmptyState } from '@brxsys/ui-kit'
import { MapPinOff } from '@brxsys/ui-kit/icons'
import { useRoute } from './router'
import { StatusPage } from './StatusPage'
import { CreateForm } from './vms/CreateForm'
import { VmPage, type VmTab } from './vms/VmPage'

/**
 * - `/create`: the create form, in the environment core's *New environment* modal;
 * - `/environments/<name>[/terminal|/screen|/snapshots]`: a VM's page, in the core's page for it;
 * - `/settings/status`: whether Incus runs, in the system's settings.
 */
export default function App() {
  const route = useRoute()
  if (route === '/settings/status') return <StatusPage />
  if (route === '/create' || route === '/create/') return <CreateForm />
  const vm = /^\/environments\/([a-z][a-z0-9-]*)(?:\/(terminal|screen|snapshots))?\/?$/.exec(route)
  if (vm) {
    // Keyed by name, so another VM starts fresh.
    return <VmPage key={vm[1]} name={vm[1]} tab={(vm[2] as VmTab | undefined) ?? 'overview'} />
  }
  return <EmptyState className="not-found" icon={<MapPinOff />} title="Nothing here" />
}
