import {
  Banner,
  Button,
  Card,
  CardHeader,
  Checkbox,
  EmptyState,
  FileDrop,
  Input,
  List,
  ListItem,
  Modal,
  Pill,
  Stack,
  Steps,
  formatBytes,
  useToast,
  type Step,
  type Tone,
} from '@brxsys/ui-kit'
import { Box, Plus, Search, Trash2, Upload } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState } from 'react'
import { ApiError } from '../../api'
import { useAuth } from '../../auth/AuthContext'
import {
  PERMISSIONS,
  PermissionsRequiredError,
  installPackage,
  type Package,
  type UploadProgress,
} from '../../packages'

/** How often the list refreshes, so container states (crashes, restarts) show up. */
const REFRESH_MS = 5000

function statusPill(status: string): { tone: Tone; label: string } {
  switch (status) {
    case 'running':
      return { tone: 'green', label: 'Running' }
    case 'restarting':
      return { tone: 'peach', label: 'Restarting' }
    case 'created':
    case 'exited':
      return { tone: 'neutral', label: 'Stopped' }
    case 'missing':
    case 'dead':
      return { tone: 'rose', label: 'Not running' }
    default:
      return { tone: 'neutral', label: status.charAt(0).toUpperCase() + status.slice(1) }
  }
}

export function PackagesSection() {
  const { authFetch } = useAuth()
  const [packages, setPackages] = useState<Package[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  /** Bumped after an install or uninstall to reload right away. */
  const [reloads, setReloads] = useState(0)
  const reload = useCallback(() => setReloads((count) => count + 1), [])
  // The package stays set while the dialog closes, so its text doesn't change under it.
  const [uninstalling, setUninstalling] = useState<{ pkg: Package; open: boolean } | null>(null)
  const [installOpen, setInstallOpen] = useState(false)
  const [query, setQuery] = useState('')

  useEffect(() => {
    let cancelled = false
    const fetchPackages = async () => {
      try {
        const list = await authFetch<Package[]>('/api/packages')
        if (cancelled) return
        setPackages(list)
        setLoadError(null)
      } catch (err) {
        if (!cancelled) setLoadError(err instanceof Error ? err.message : String(err))
      }
    }
    void fetchPackages()
    const timer = window.setInterval(() => void fetchPackages(), REFRESH_MS)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [authFetch, reloads])

  const needle = query.trim().toLowerCase()
  const shown = packages?.filter((pkg) => pkg.name.includes(needle))

  return (
    <>
      <div className="package-toolbar">
        <Input
          variant="raised"
          icon={<Search />}
          placeholder="Search packages"
          aria-label="Search packages"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        <Button variant="primary" icon={<Plus />} onClick={() => setInstallOpen(true)}>
          Install package
        </Button>
      </div>

      <Card>
        <CardHeader
          title="Installed packages"
          aside={packages && `${packages.length} installed`}
        />
        {loadError && <Banner title="Couldn't load the packages">{loadError}</Banner>}
        {packages === null && !loadError && (
          <div className="settings-loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {packages?.length === 0 && (
          <EmptyState
            icon={<Box />}
            title="No packages yet"
            action={
              <Button icon={<Plus />} onClick={() => setInstallOpen(true)}>
                Install package
              </Button>
            }
          />
        )}
        {packages && packages.length > 0 && shown?.length === 0 && (
          <EmptyState
            icon={<Search />}
            title="No matches"
          />
        )}
        {shown && shown.length > 0 && (
          <List>
            {shown.map((pkg) => (
              <PackageRow
                key={pkg.name}
                pkg={pkg}
                onUninstall={() => setUninstalling({ pkg, open: true })}
              />
            ))}
          </List>
        )}
      </Card>

      {/* Stays mounted while closed, so an install keeps going (and reports back) after "Hide". */}
      <InstallModal open={installOpen} onClose={() => setInstallOpen(false)} onInstalled={reload} />

      {uninstalling && (
        <UninstallModal
          pkg={uninstalling.pkg}
          open={uninstalling.open}
          onClose={() => setUninstalling({ ...uninstalling, open: false })}
          onUninstalled={reload}
        />
      )}
    </>
  )
}

function PackageRow({ pkg, onUninstall }: { pkg: Package; onUninstall: () => void }) {
  const status = statusPill(pkg.status)
  return (
    <ListItem
      leading={<img className="package-icon" src={pkg.icon_url} alt="" width={36} height={36} />}
      title={
        <>
          {pkg.name}
          <Pill>{pkg.version}</Pill>
          {pkg.permissions.map((permission) => (
            <Pill key={permission} tone="peach">
              {PERMISSIONS[permission]?.label ?? permission}
            </Pill>
          ))}
        </>
      }
      meta={
        <Pill tone={status.tone} dot>
          {status.label}
        </Pill>
      }
      actions={
        <Button size="sm" variant="soft-danger" onClick={onUninstall}>
          Uninstall…
        </Button>
      }
    />
  )
}

type InstallState =
  | { phase: 'idle' }
  | { phase: 'uploading'; progress: UploadProgress | null }
  | { phase: 'installing' }

function InstallModal({
  open,
  onClose,
  onInstalled,
}: {
  open: boolean
  onClose: () => void
  onInstalled: () => void
}) {
  const { token, logout } = useAuth()
  const toast = useToast()
  const [file, setFile] = useState<File | null>(null)
  const [state, setState] = useState<InstallState>({ phase: 'idle' })
  const [error, setError] = useState<string | null>(null)
  /** Permissions the server asked for; the user grants them and installs again. */
  const [requested, setRequested] = useState<string[]>([])
  const [grants, setGrants] = useState<string[]>([])
  const abort = useRef<AbortController | null>(null)

  const busy = state.phase !== 'idle'
  const allGranted = requested.every((permission) => grants.includes(permission))

  const reset = (next: File | null = null) => {
    setFile(next)
    setError(null)
    setRequested([])
    setGrants([])
  }

  const install = async () => {
    if (!file) return
    setError(null)
    setState({ phase: 'uploading', progress: null })
    abort.current = new AbortController()
    try {
      const result = await installPackage(file, grants, {
        token,
        signal: abort.current.signal,
        onProgress: (progress) => setState({ phase: 'uploading', progress }),
        onUploaded: () => setState({ phase: 'installing' }),
      })
      const { name, version } = result.package
      toast({ message: `${name} ${version} ${result.created ? 'installed' : 'upgraded'}` })
      reset()
      onInstalled()
      onClose()
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return
      if (err instanceof PermissionsRequiredError) {
        setRequested(err.permissions)
      } else if (err instanceof ApiError && err.status === 401) {
        logout()
      } else {
        setError(err instanceof Error ? err.message : String(err))
      }
    } finally {
      abort.current = null
      setState({ phase: 'idle' })
    }
  }

  // Closing cancels an upload in progress. Once uploaded, the server finishes the install anyway,
  // so closing only hides the dialog; the result still shows up as a toast.
  const close = () => {
    if (state.phase === 'uploading') abort.current?.abort()
    if (state.phase === 'idle') reset()
    onClose()
  }

  return (
    <Modal
      open={open}
      onClose={close}
      icon={<Upload />}
      title="Install a package"
      actions={
        <>
          <Button onClick={close}>{state.phase === 'installing' ? 'Hide' : 'Cancel'}</Button>
          <Button
            variant="primary"
            disabled={!file || !allGranted}
            loading={busy}
            onClick={() => void install()}
          >
            {busy ? 'Installing…' : requested.length > 0 ? 'Grant and install' : 'Install'}
          </Button>
        </>
      }
    >
      <Stack gap={4}>
        <FileDrop
          file={file}
          onFileChange={reset}
          accept=".brx"
          label="Choose a .brx package"
          disabled={busy}
        />

        {requested.length > 0 && (
          <Banner tone="peach" title="This package asks for extra permissions">
            <Stack gap={3} className="install-permissions">
              {requested.map((permission) => (
                <Checkbox
                  key={permission}
                  label={PERMISSIONS[permission]?.label ?? permission}
                  description={PERMISSIONS[permission]?.description}
                  checked={grants.includes(permission)}
                  disabled={busy}
                  onChange={(event) =>
                    setGrants((current) =>
                      event.target.checked
                        ? [...current, permission]
                        : current.filter((granted) => granted !== permission),
                    )
                  }
                />
              ))}
            </Stack>
          </Banner>
        )}

        {busy && <Steps items={installSteps(state)} />}

        {error && <Banner title="Couldn't install the package">{error}</Banner>}
      </Stack>
    </Modal>
  )
}

function installSteps(state: InstallState): Step[] {
  const uploading = state.phase === 'uploading'
  const progress = uploading ? state.progress : null
  return [
    {
      title: 'Uploading',
      description: progress
        ? `${formatBytes(progress.loaded)} of ${formatBytes(progress.total)}`
        : uploading
          ? 'Starting…'
          : undefined,
      status: uploading ? 'active' : 'done',
    },
    {
      title: 'Installing',
      status: uploading ? 'pending' : 'active',
    },
  ]
}

function UninstallModal({
  pkg,
  open,
  onClose,
  onUninstalled,
}: {
  pkg: Package
  open: boolean
  onClose: () => void
  onUninstalled: () => void
}) {
  const { authFetch } = useAuth()
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const name = pkg.name

  const close = () => {
    if (busy) return
    setError(null)
    onClose()
  }

  const uninstall = async () => {
    setBusy(true)
    setError(null)
    try {
      await authFetch(`/api/packages/${encodeURIComponent(name)}`, { method: 'DELETE' })
      toast({ message: `${name} uninstalled` })
      onClose()
      onUninstalled()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open={open}
      onClose={close}
      icon={<Trash2 />}
      tone="rose"
      title={`Uninstall ${name}?`}
      description="Its data is kept, so you can install it again later."
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="danger" loading={busy} onClick={() => void uninstall()}>
            Uninstall
          </Button>
        </>
      }
    >
      {error && <Banner title="Couldn't uninstall">{error}</Banner>}
    </Modal>
  )
}
