import { EmptyState } from '@brxsys/ui-kit'
import { MapPinOff } from '@brxsys/ui-kit/icons'
import { useRoute } from './router'
import { StatusPage } from './StatusPage'
import { VmPage, type VmTab } from './vms/VmPage'
import { VmsPage } from './vms/VmsPage'

/**
 * - `/settings/status`, `/settings/vms`: settings pages, which the system shows in its settings;
 * - `/vms/<name>[/terminal|/screen]`: a VM, as a page of its own.
 */
export default function App() {
  const route = useRoute()
  if (route === '/settings/status') return <StatusPage />
  if (route === '/settings/vms') return <VmsPage />
  const vm = /^\/vms\/([a-z][a-z0-9-]*)(?:\/(terminal|screen))?\/?$/.exec(route)
  if (vm) {
    // Keyed by name, so another VM starts fresh.
    return <VmPage key={vm[1]} name={vm[1]} tab={(vm[2] as VmTab | undefined) ?? 'overview'} />
  }
  return <EmptyState className="not-found" icon={<MapPinOff />} title="Nothing here" />
}
