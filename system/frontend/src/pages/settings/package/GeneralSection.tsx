import {
  Banner,
  Button,
  Card,
  CardHeader,
  CodeBlock,
  DescriptionList,
  Pill,
  formatTimeAgo,
  useToast,
} from '@brxsys/ui-kit'
import { RotateCw } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'
import { useAuth } from '../../../auth/AuthContext'
import { PERMISSIONS, statusPill, type Package } from '../../../packages'
import { navigate } from '../../../router'
import type { PackageSectionProps } from './sections'
import { UninstallModal } from './UninstallModal'

export function GeneralSection({ pkg, reload }: PackageSectionProps) {
  const { authFetch } = useAuth()
  const toast = useToast()
  const [uninstallOpen, setUninstallOpen] = useState(false)
  const [restarting, setRestarting] = useState(false)
  const [restartError, setRestartError] = useState<string | null>(null)
  const status = statusPill(pkg.status)

  const restart = async () => {
    setRestarting(true)
    setRestartError(null)
    try {
      await authFetch<Package>(`/api/packages/${encodeURIComponent(pkg.name)}/restart`, {
        method: 'POST',
      })
      toast({ message: `${pkg.name} restarted` })
      reload()
    } catch (err) {
      setRestartError(err instanceof Error ? err.message : String(err))
    } finally {
      setRestarting(false)
    }
  }

  const restartButton = (variant: 'primary' | 'soft') => (
    <Button
      variant={variant}
      icon={<RotateCw />}
      loading={restarting}
      onClick={() => void restart()}
    >
      Restart
    </Button>
  )

  return (
    <>
      {pkg.crash && (
        <Banner title={`${pkg.name} kept crashing, so it was stopped`} actions={restartButton('primary')}>
          It last exited with code {pkg.crash.exit_code}, {formatTimeAgo(pkg.crash.at)}.
        </Banner>
      )}
      {restartError && <Banner title="Couldn't restart">{restartError}</Banner>}

      <Card>
        <CardHeader title="General" actions={!pkg.crash && restartButton('soft')} />
        <DescriptionList
          items={[
            { label: 'Version', value: pkg.version },
            {
              label: 'Status',
              value: (
                <Pill tone={status.tone} dot>
                  {status.label}
                </Pill>
              ),
            },
            {
              label: 'Permissions',
              value:
                pkg.permissions.length > 0 ? (
                  <span className="package-permissions">
                    {pkg.permissions.map((permission) => (
                      <Pill key={permission} tone="peach">
                        {PERMISSIONS[permission]?.label ?? permission}
                      </Pill>
                    ))}
                  </span>
                ) : (
                  'None'
                ),
            },
            { label: 'Installed', value: formatTimeAgo(pkg.installed_at) },
            { label: 'Updated', value: formatTimeAgo(pkg.updated_at) },
          ]}
        />
      </Card>

      {pkg.crash && <CrashOutput name={pkg.name} crashedAt={pkg.crash.at} />}

      <Card>
        <CardHeader
          title="Uninstall"
          description="Its data is kept, so you can install it again later. Its snapshots are deleted."
          actions={
            <Button variant="soft-danger" onClick={() => setUninstallOpen(true)}>
              Uninstall…
            </Button>
          }
        />
      </Card>

      <UninstallModal
        pkg={pkg}
        open={uninstallOpen}
        onClose={() => setUninstallOpen(false)}
        onUninstalled={() => navigate('/settings/packages', { replace: true })}
      />
    </>
  )
}

/** What the package wrote before it was stopped, loaded once per crash. */
function CrashOutput({ name, crashedAt }: { name: string; crashedAt: string }) {
  const { authFetch } = useAuth()
  const [output, setOutput] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const block = useRef<HTMLPreElement>(null)

  // The last lines matter most.
  useEffect(() => {
    if (block.current) block.current.scrollTop = block.current.scrollHeight
  }, [output])

  useEffect(() => {
    let cancelled = false
    authFetch<{ output: string }>(`/api/packages/${encodeURIComponent(name)}/logs`).then(
      (logs) => {
        if (!cancelled) setOutput(logs.output)
      },
      (err: unknown) => {
        if (!cancelled) setError(err instanceof Error ? err.message : String(err))
      },
    )
    return () => {
      cancelled = true
    }
  }, [authFetch, name, crashedAt])

  return (
    <Card>
      <CardHeader title="Output" description="What it wrote before it was stopped." />
      {error && <Banner title="Couldn't load the output">{error}</Banner>}
      {output !== null && (
        <CodeBlock ref={block} className="package-output">{output.trimEnd() || 'Nothing'}</CodeBlock>
      )}
    </Card>
  )
}
