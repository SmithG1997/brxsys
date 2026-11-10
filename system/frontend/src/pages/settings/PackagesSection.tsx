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
} from '@brxsys/ui-kit'
import { Box, ChevronRight, Plus, Search, Upload } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState } from 'react'
import { ApiError } from '../../api'
import { useAuth } from '../../auth/AuthContext'
import {
  PERMISSIONS,
  PermissionsRequiredError,
  installPackage,
  statusPill,
  type Package,
  type UploadProgress,
} from '../../packages'
import { navigate } from '../../router'
import { packageSettingsPath } from './package/sections'

/** How often the list refreshes, so container states (crashes, restarts) show up. */
const REFRESH_MS = 5000

export function PackagesSection() {
  const { authFetch } = useAuth()
  const [packages, setPackages] = useState<Package[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  /** Bumped after an install to reload right away. */
  const [reloads, setReloads] = useState(0)
  const reload = useCallback(() => setReloads((count) => count + 1), [])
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

  const installed = packages?.filter((pkg) => pkg.kind === 'package').length ?? 0
  const dev = (packages?.length ?? 0) - installed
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
          title="Packages"
          aside={
            packages &&
            [`${installed} installed`, dev > 0 && `${dev} dev`].filter(Boolean).join(' · ')
          }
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
              <PackageRow key={pkg.name} pkg={pkg} />
            ))}
          </List>
        )}
      </Card>

      {/* Stays mounted while closed, so an install keeps going (and reports back) after "Hide". */}
      <InstallModal open={installOpen} onClose={() => setInstallOpen(false)} onInstalled={reload} />

    </>
  )
}

/** Opens the package's settings; the whole row is the link. */
function PackageRow({ pkg }: { pkg: Package }) {
  const status = statusPill(pkg.status)
  const open = () => navigate(packageSettingsPath(pkg.name, { section: 'general' }))
  return (
    <ListItem
      className="package-row"
      role="link"
      tabIndex={0}
      onClick={open}
      onKeyDown={(event) => {
        if (event.key === 'Enter') open()
      }}
      leading={<img className="package-icon" src={pkg.icon_url} alt="" width={36} height={36} />}
      title={
        <>
          {pkg.name}
          <Pill>{pkg.version}</Pill>
          {pkg.kind === 'tunnel' && <Pill tone="blue">Dev</Pill>}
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
      actions={<ChevronRight className="package-row-chevron" aria-hidden />}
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
