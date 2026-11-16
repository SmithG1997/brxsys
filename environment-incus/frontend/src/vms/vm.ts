import { formatBytes, type Tone } from '@brxsys/ui-kit'

export type Vm = {
  name: string
  /** Incus' status in lowercase, or `creating` and `failed` while it's being made. */
  status: string
  image: string | null
  cpus: number | null
  memory: number | null
  disk: number | null
  addresses: string[]
  /** Whether it has booted far enough for a terminal. */
  agent: boolean
  progress: string | null
  error: string | null
  created_at: string | null
}

export type Image = { id: string; name: string }

const STATUSES: Record<string, { label: string; tone: Tone }> = {
  running: { label: 'Running', tone: 'green' },
  stopped: { label: 'Stopped', tone: 'neutral' },
  creating: { label: 'Creating', tone: 'blue' },
  starting: { label: 'Starting', tone: 'blue' },
  stopping: { label: 'Stopping', tone: 'blue' },
  frozen: { label: 'Paused', tone: 'peach' },
  failed: { label: 'Failed', tone: 'rose' },
  error: { label: 'Error', tone: 'rose' },
}

export function statusOf(vm: Vm): { label: string; tone: Tone } {
  return (
    STATUSES[vm.status] ?? {
      label: vm.status.charAt(0).toUpperCase() + vm.status.slice(1),
      tone: 'neutral',
    }
  )
}

const GIB = 1024 ** 3

/** Sizes are set in whole GB, so they're shown that way. */
function size(bytes: number) {
  return bytes % GIB === 0 ? `${bytes / GIB} GB` : formatBytes(bytes)
}

/** "2 CPUs · 4 GB memory · 20 GB disk" */
export function resourcesOf(vm: Vm) {
  return [
    vm.cpus !== null && `${vm.cpus} CPU${vm.cpus === 1 ? '' : 's'}`,
    vm.memory !== null && `${size(vm.memory)} memory`,
    vm.disk !== null && `${size(vm.disk)} disk`,
  ]
    .filter(Boolean)
    .join(' · ')
}
