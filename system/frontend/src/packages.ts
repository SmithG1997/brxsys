import type { Tone } from '@brxsys/ui-kit'
import { ApiError } from './api'

/** An installed package, or a connected dev tunnel (`kind: 'tunnel'`), which has only what its
 * manifest says: no container, data or snapshots on the system. */
export type Package = {
  name: string
  kind: 'package' | 'tunnel'
  version: string
  port: number
  data_dir: string
  /** Granted permissions. */
  permissions: string[]
  /** From the manifest, for packages to find each other by. */
  labels: Record<string, string>
  icon_url: string
  /**
   * Docker container state (`running`, `exited`, ...), `missing`, `restarting` while it's restarted
   * after a crash, or `crashed` when it crashed too often and was left stopped.
   */
  status: string
  /** Set when `status` is `crashed`. */
  crash: { at: string; exit_code: number } | null
  /** For a tunnel, when it connected. */
  installed_at: string
  updated_at: string
  /** Set for tunnels. */
  tunnel: { connected_by: string; open_requests: number } | null
}

/** A package's image and data saved together, see `backend/src/packages/snapshots.rs`. */
export type Snapshot = {
  id: number
  package: string
  label: string | null
  /** The package's version in the snapshot. */
  version: string
  /** Size of the saved data, in bytes. */
  size: number
  created_at: string
}

export type SnapshotList = {
  /** How many snapshots a package can keep. */
  limit: number
  /** Newest first. */
  snapshots: Snapshot[]
}

/** How a container state reads in the UI. */
export function statusPill(status: string): { tone: Tone; label: string } {
  switch (status) {
    case 'running':
      return { tone: 'green', label: 'Running' }
    case 'restarting':
      return { tone: 'peach', label: 'Restarting' }
    case 'created':
    case 'exited':
      return { tone: 'neutral', label: 'Stopped' }
    case 'crashed':
      return { tone: 'rose', label: 'Crashed' }
    case 'missing':
    case 'dead':
      return { tone: 'rose', label: 'Not running' }
    default:
      return { tone: 'neutral', label: status.charAt(0).toUpperCase() + status.slice(1) }
  }
}

/** What each permission a package can request lets it do, shown before granting it. */
export const PERMISSIONS: Record<string, { label: string; description: string }> = {
  docker_host_access: {
    label: 'Docker host access',
    description: 'It can control the whole system, including other packages.',
  },
  privileged: {
    label: 'Privileged container',
    description: 'It runs with full access to the host, e.g. to run containers of its own.',
  },
}

/** Thrown when the package requests permissions that weren't granted. */
export class PermissionsRequiredError extends ApiError {
  readonly permissions: string[]

  constructor(message: string, permissions: string[]) {
    super(403, message)
    this.permissions = permissions
  }
}

export type UploadProgress = { loaded: number; total: number }

export type UploadHandlers = {
  token: string | null
  onProgress?: (progress: UploadProgress) => void
  /** The file is uploaded; the server is now loading the image and starting the container. */
  onUploaded?: () => void
  signal?: AbortSignal
}

/**
 * Installs (or upgrades) a package. Uses XHR rather than fetch, because fetch can't report upload
 * progress and package files carry whole Docker images.
 */
export function installPackage(
  file: File,
  grants: string[],
  { token, onProgress, onUploaded, signal }: UploadHandlers,
): Promise<{ package: Package; created: boolean }> {
  const form = new FormData()
  for (const grant of grants) form.append('grant', grant)
  form.append('file', file)

  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest()
    xhr.open('POST', '/api/packages')
    xhr.responseType = 'json'
    if (token) xhr.setRequestHeader('Authorization', `Bearer ${token}`)

    xhr.upload.onprogress = (event) => onProgress?.({ loaded: event.loaded, total: event.total })
    xhr.upload.onload = () => onUploaded?.()
    xhr.onload = () => {
      const body = xhr.response as { error?: string; permissions?: string[] } | Package | null
      if (xhr.status >= 200 && xhr.status < 300) {
        resolve({ package: body as Package, created: xhr.status === 201 })
        return
      }
      const error = body as { error?: string; permissions?: string[] } | null
      const message = error?.error ?? `HTTP ${xhr.status}`
      reject(
        error?.permissions
          ? new PermissionsRequiredError(message, error.permissions)
          : new ApiError(xhr.status, message),
      )
    }
    xhr.onerror = () => reject(new ApiError(0, 'The upload failed. Is the system reachable?'))
    xhr.onabort = () => reject(new DOMException('The upload was cancelled', 'AbortError'))
    signal?.addEventListener('abort', () => xhr.abort(), { once: true })

    xhr.send(form)
  })
}
