import {
  Avatar,
  Banner,
  Button,
  Card,
  CardHeader,
  EmptyState,
  List,
  ListItem,
  Pill,
  formatTimeAgo,
  useToast,
} from '@brxsys/ui-kit'
import { Cable } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { useAuth } from '../../auth/AuthContext'
import { navigate } from '../../router'
import { packageSettingsPath } from './package/sections'

export type DevTunnel = {
  name: string
  version: string
  /** Who connected it. */
  connected_by: string
  connected_at: string
  /** From the manifest, like a package's. */
  labels: Record<string, string>
  open_requests: number
}

/** Tunnels come and go with their dev clients, so the list keeps refreshing. */
const REFRESH_MS = 5000

export function DevTunnelsSection() {
  const { authFetch } = useAuth()
  const toast = useToast()
  const [tunnels, setTunnels] = useState<DevTunnel[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [reloads, setReloads] = useState(0)
  const [disconnecting, setDisconnecting] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    const fetchTunnels = async () => {
      try {
        const list = await authFetch<DevTunnel[]>('/api/tunnels')
        if (cancelled) return
        setTunnels(list)
        setLoadError(null)
      } catch (err) {
        if (!cancelled) setLoadError(err instanceof Error ? err.message : String(err))
      }
    }
    void fetchTunnels()
    const timer = window.setInterval(() => void fetchTunnels(), REFRESH_MS)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [authFetch, reloads])

  const disconnect = async (name: string) => {
    setDisconnecting(name)
    try {
      await authFetch(`/api/tunnels/${encodeURIComponent(name)}`, { method: 'DELETE' })
      toast({ message: `${name} disconnected` })
    } catch (err) {
      toast({
        message: `Couldn't disconnect ${name}: ${err instanceof Error ? err.message : String(err)}`,
        tone: 'rose',
      })
    } finally {
      setDisconnecting(null)
      setReloads((count) => count + 1)
    }
  }

  return (
    <Card>
      <CardHeader title="Dev tunnels" aside={tunnels && `${tunnels.length} connected`} />
      {loadError && <Banner title="Couldn't load the dev tunnels">{loadError}</Banner>}
      {tunnels === null && !loadError && (
        <div className="settings-loading">
          <span className="bx-spinner" aria-label="Loading" />
        </div>
      )}
      {tunnels?.length === 0 && (
        <EmptyState
          icon={<Cable />}
          title="No dev tunnels"
          description="They show up here while a dev client is connected."
        />
      )}
      {tunnels && tunnels.length > 0 && (
        <List>
          {tunnels.map((tunnel) => (
            <ListItem
              key={tunnel.name}
              leading={<Avatar name={tunnel.name} size={36} />}
              title={
                <>
                  {tunnel.name}
                  <Pill>{tunnel.version}</Pill>
                </>
              }
              description={[
                `by ${tunnel.connected_by}`,
                `connected ${formatTimeAgo(tunnel.connected_at)}`,
                tunnel.open_requests > 0 &&
                  `${tunnel.open_requests} open request${tunnel.open_requests === 1 ? '' : 's'}`,
              ]
                .filter(Boolean)
                .join(' · ')}
              actions={
                <>
                  <Button
                    size="sm"
                    variant="soft"
                    onClick={() =>
                      navigate(packageSettingsPath(tunnel.name, { section: 'general' }))
                    }
                  >
                    Settings
                  </Button>
                  <Button
                    size="sm"
                    variant="soft-danger"
                    loading={disconnecting === tunnel.name}
                    onClick={() => void disconnect(tunnel.name)}
                  >
                    Disconnect
                  </Button>
                </>
              }
            />
          ))}
        </List>
      )}
    </Card>
  )
}
