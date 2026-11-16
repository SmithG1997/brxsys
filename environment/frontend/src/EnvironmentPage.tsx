import { Banner, Breadcrumbs, Button, EmptyState } from '@brxsys/ui-kit'
import { ArrowLeft, ServerOff } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { loadSnapshot, providerLabel } from './environments'
import { EnvironmentStatus } from './EnvironmentsPage'
import { ProviderFrame } from './ProviderFrame'
import { navigate, routeState } from './router'
import { usePolling } from './usePolling'

const REFRESH_MS = 5000
/** Just made: how long to wait for the provider to list it, asking every `CREATED_POLL_MS`. */
const CREATED_WAIT_MS = 10_000
const CREATED_POLL_MS = 1000

/**
 * An environment's page (`/environments/<name>`, with `?provider=<package>` for one whose name
 * another provider has): its name and status, and then its provider's detail iframe, which is
 * all the rest (overview, terminal, screen, settings: whatever the provider has).
 */
export function EnvironmentPage({ name, provider }: { name: string; provider: string | null }) {
  const { data: snapshot, error, reload } = usePolling(loadSnapshot, REFRESH_MS)
  // Opened right after its provider made it: it may not be in the list yet.
  const [waiting, setWaiting] = useState(() => routeState()?.created === true)
  const environment = snapshot?.environments.find(
    (candidate) =>
      candidate.name === name && (provider ? candidate.provider === provider : !candidate.conflict),
  )
  const missing = !!snapshot && !environment

  // Only this time: not when the page is reloaded later.
  useEffect(() => {
    if (routeState()?.created) window.history.replaceState(null, '')
  }, [])
  useEffect(() => {
    if (!waiting) return
    const stop = window.setTimeout(() => setWaiting(false), CREATED_WAIT_MS)
    return () => window.clearTimeout(stop)
  }, [waiting])
  useEffect(() => {
    if (!waiting || !missing) return
    const again = window.setInterval(reload, CREATED_POLL_MS)
    return () => window.clearInterval(again)
  }, [waiting, missing, reload])

  const crumbs = [{ label: 'Environments', onClick: () => navigate('/') }, { label: name }]

  if (missing && !waiting) {
    return (
      <div className="page">
        <Breadcrumbs items={crumbs} />
        <EmptyState
          className="not-found"
          icon={<ServerOff />}
          title={`There's no environment ${name}`}
          action={<BackToList />}
        />
      </div>
    )
  }

  return (
    <div className="environment-page">
      <Breadcrumbs items={crumbs} />
      <header className="environment-header">
        <h1 className="environment-title">{name}</h1>
        {environment && <EnvironmentStatus environment={environment} />}
        {environment && (
          <span className="environment-provider">{providerLabel(environment.provider_name, environment.provider)}</span>
        )}
      </header>
      {error && <Banner title="Couldn't load the environment">{error}</Banner>}
      {environment?.reason && (
        <Banner tone={environment.status === 'error' || environment.status === 'unavailable' ? 'rose' : 'blue'} title={environment.reason} />
      )}
      {environment?.conflict && environment.conflict !== environment.reason && (
        <Banner tone="rose" title={environment.conflict} />
      )}
      {!environment && (
        <div className="loading">
          <span className="bx-spinner" aria-label="Loading" />
        </div>
      )}
      {environment && (
        <ProviderFrame
          key={`${environment.provider}${environment.detail_url}`}
          provider={environment.provider}
          path={environment.detail_url}
          title={`${name} (${environment.provider_name})`}
          className="detail-frame"
          onMessage={(message) => {
            if (message.type === 'brxsys-environment:deleted' && message.name === name) navigate('/')
            else if (message.type === 'brxsys-environment:changed') reload()
          }}
        />
      )}
    </div>
  )
}

/** The way back to the list, from a page that's not there. */
export function BackToList() {
  return (
    <Button size="sm" icon={<ArrowLeft />} onClick={() => navigate('/')}>
      All environments
    </Button>
  )
}
