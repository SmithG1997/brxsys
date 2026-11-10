import { Banner, Card, CardHeader, DescriptionList, Pill } from '@brxsys/ui-kit'
import { useEffect, useState } from 'react'
import { session } from './session'

type Status =
  | { state: 'running'; version: string; storage: string; instances: number }
  | { state: 'unavailable'; error: string }

/** How often the status is asked again, so starting or stopping Incus shows up. */
const REFRESH_MS = 5000

/** The sandbox has only a settings page (`/settings`) so far, which the system shows in its
 * settings: whether its Incus runs, and what it has. */
export default function App() {
  const [status, setStatus] = useState<Status | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    const load = async () => {
      try {
        const response = await session.fetch('api/status')
        if (!response.ok) throw new Error(`request failed (${response.status})`)
        const next = (await response.json()) as Status
        if (!cancelled) {
          setStatus(next)
          setError(null)
        }
      } catch (err) {
        if (!cancelled) setError(err instanceof Error ? err.message : String(err))
      }
    }
    void load()
    const timer = window.setInterval(() => void load(), REFRESH_MS)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [])

  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      <Card>
        <CardHeader
          title="Incus"
          aside={
            status &&
            (status.state === 'running' ? (
              <Pill tone="green" dot>
                Running
              </Pill>
            ) : (
              <Pill tone="rose" dot>
                Not running
              </Pill>
            ))
          }
        />
        {error && <Banner title="Couldn't get the status">{error}</Banner>}
        {status?.state === 'unavailable' && <Banner title="Incus isn't available">{status.error}</Banner>}
        {status?.state === 'running' && (
          <DescriptionList
            items={[
              { label: 'Version', value: status.version },
              { label: 'Storage', value: status.storage },
              { label: 'Environments', value: status.instances },
            ]}
          />
        )}
      </Card>
    </div>
  )
}
