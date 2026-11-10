import { Container, PageHeader } from '@brxsys/ui-kit'
import { useEffect, useState, useSyncExternalStore } from 'react'
import { session } from './session'

type Me = { user: { id: number; username: string } | null }

export default function App() {
  const state = useSyncExternalStore(session.subscribe, session.getState)
  const token = state.status === 'ready' ? state.grant.token : null
  const [me, setMe] = useState<Me | null>(null)

  // Asked through the backend, so it shows what the system tells the package.
  useEffect(() => {
    let cancelled = false
    session
      .fetch('api/me')
      .then((res) => res.json() as Promise<Me>)
      .then((data) => !cancelled && setMe(data))
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [token])

  return (
    <Container className="page">
      <PageHeader
        title="Hello world"
        description={me?.user ? `Signed in as ${me.user.username}` : undefined}
      />
    </Container>
  )
}
