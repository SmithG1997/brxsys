import { Button, EmptyState } from '@brxsys/ui-kit'
import { Compass } from '@brxsys/ui-kit/icons'
import { navigate } from '../router'

export function NotFoundPage() {
  return (
    <EmptyState
      icon={<Compass />}
      title="Nothing here"
      description="This page doesn't exist."
      action={<Button onClick={() => navigate('/')}>Back to the dashboard</Button>}
    />
  )
}
