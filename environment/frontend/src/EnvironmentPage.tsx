import { Banner, Breadcrumbs, EmptyState } from '@brxsys/ui-kit'
import { ServerOff } from '@brxsys/ui-kit/icons'
import { loadSnapshot } from './environments'
import { EnvironmentStatus } from './EnvironmentsPage'
import { ProviderFrame } from './ProviderFrame'
import { navigate } from './router'
import { usePolling } from './usePolling'

const REFRESH_MS = 5000

/**
 * An environment's page (`/environments/<name>`, with `?provider=<package>` for one whose name
 * another provider has): its name and status, and then its provider's detail iframe, which is
 * all the rest (overview, terminal, screen, settings: whatever the provider has).
 */
export function EnvironmentPage({ name, provider }: { name: string; provider: string | null }) {
  const { data: snapshot, error, reload } = usePolling(loadSnapshot, REFRESH_MS)
  const environment = snapshot?.environments.find(
    (candidate) =>
      candidate.name === name && (provider ? candidate.provider === provider : !candidate.conflict),
  )
  const crumbs = [{ label: 'Environments', onClick: () => navigate('/') }, { label: name }]

  if (snapshot && !environment) {
    return (
      <div className="page">
        <Breadcrumbs items={crumbs} />
        <EmptyState className="not-found" icon={<ServerOff />} title={`There's no environment ${name}`} />
      </div>
    )
  }

  return (
    <div className="environment-page">
      <Breadcrumbs items={crumbs} />
      <header className="environment-header">
        <h1 className="environment-title">{name}</h1>
        {environment && <EnvironmentStatus environment={environment} />}
        {environment && <span className="environment-provider">{environment.provider_name}</span>}
      </header>
      {error && <Banner title="Couldn't load the environment">{error}</Banner>}
      {environment?.reason && (
        <Banner tone={environment.status === 'error' || environment.status === 'unavailable' ? 'rose' : 'blue'} title={environment.reason} />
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
