import { Banner, Button, Card, CardHeader, EmptyState, Pill, Table } from '@brxsys/ui-kit'
import { Plus, Server } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { environmentRoute, loadSnapshot, statusOf, type Environment } from './environments'
import { PHONE_MEDIA, useMedia } from './media'
import { NewEnvironmentModal } from './NewEnvironmentModal'
import { navigate } from './router'
import { usePolling } from './usePolling'

const REFRESH_MS = 5000

export function EnvironmentStatus({ environment }: { environment: Environment }) {
  const { label, tone } = statusOf(environment)
  return (
    <Pill tone={tone} dot>
      {label}
    </Pill>
  )
}

/** The page (`/`): every provider's environments in one list, and making new ones. An environment
 * opens as a page of its own; on phones they're cards instead of a table's rows. */
export function EnvironmentsPage() {
  const { data: snapshot, error, reload } = usePolling(loadSnapshot, REFRESH_MS)
  const [creating, setCreating] = useState(false)
  const phone = useMedia(PHONE_MEDIA)
  const open = (environment: Environment) => navigate(environmentRoute(environment))
  const creators = snapshot?.providers.filter((provider) => provider.create_url && !provider.error) ?? []
  const unreachable = snapshot?.providers.filter((provider) => provider.error) ?? []
  const environments = snapshot?.environments ?? []

  return (
    <div className="page">
      <Card>
        <CardHeader
          title="Environments"
          description="Where the agent works: VMs, containers and machines, from every provider."
          actions={
            <Button
              size="sm"
              variant="primary"
              icon={<Plus />}
              disabled={!snapshot}
              onClick={() => setCreating(true)}
            >
              New environment
            </Button>
          }
        />
        {error && <Banner title="Couldn't load the environments">{error}</Banner>}
        {snapshot?.error && <Banner title="Couldn't find the providers">{snapshot.error}</Banner>}
        {unreachable.map((provider) => (
          <Banner key={provider.package} tone="peach" title={`${provider.name} is unavailable`}>
            {provider.error}
          </Banner>
        ))}
        {snapshot === null && !error && (
          <div className="loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {snapshot && environments.length === 0 && (
          <EmptyState
            icon={<Server />}
            title="No environments yet"
            description={
              snapshot.providers.length === 0
                ? 'Install a provider (such as environment-incus) to make one.'
                : undefined
            }
          />
        )}
        {environments.length > 0 && phone && <EnvironmentCards environments={environments} onOpen={open} />}
        {environments.length > 0 && !phone && (
          <Table className="environment-table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Status</th>
                <th>Provider</th>
                <th>Details</th>
              </tr>
            </thead>
            <tbody>
              {environments.map((environment) => (
                <tr
                  key={`${environment.provider}/${environment.name}`}
                  className="environment-row"
                  onClick={() => open(environment)}
                >
                  <td className="bx-table-strong">
                    <button
                      type="button"
                      className="environment-link"
                      onClick={(event) => {
                        event.stopPropagation()
                        open(environment)
                      }}
                    >
                      {environment.name}
                    </button>
                  </td>
                  <td>
                    <EnvironmentStatus environment={environment} />
                    {environment.reason && <span className="environment-reason">{environment.reason}</span>}
                  </td>
                  <td>{environment.provider_name}</td>
                  <td>{environment.details?.join(' · ') || '–'}</td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Card>
      <NewEnvironmentModal
        open={creating}
        providers={creators}
        onClose={() => setCreating(false)}
        onCreated={(name) => {
          setCreating(false)
          reload()
          navigate(`/environments/${name}`)
        }}
      />
    </div>
  )
}

/** The environments as cards, one per row: a card opens its environment. */
function EnvironmentCards({
  environments,
  onOpen,
}: {
  environments: Environment[]
  onOpen: (environment: Environment) => void
}) {
  return (
    <ul className="environment-cards" aria-label="Environments">
      {environments.map((environment) => {
        const about = [environment.provider_name, ...(environment.details ?? [])].join(' · ')
        return (
          <li key={`${environment.provider}/${environment.name}`}>
            <button type="button" className="environment-card" onClick={() => onOpen(environment)}>
              <span className="environment-card-head">
                <span className="environment-card-name">{environment.name}</span>
                <EnvironmentStatus environment={environment} />
              </span>
              <span className="environment-card-about">{about}</span>
              {environment.reason && <span className="environment-reason">{environment.reason}</span>}
            </button>
          </li>
        )
      })}
    </ul>
  )
}
