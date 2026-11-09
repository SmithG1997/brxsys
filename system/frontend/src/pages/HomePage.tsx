import { Button, PageHeader } from '@brxsys/ui-kit'
import { LogOut } from '@brxsys/ui-kit/icons'
import { useAuth } from '../auth/AuthContext'

function greeting(date = new Date()) {
  const hour = date.getHours()
  if (hour < 12) return 'Good morning'
  if (hour < 18) return 'Good afternoon'
  return 'Good evening'
}

export function HomePage() {
  const { user, logout } = useAuth()

  return (
    <PageHeader
      title={`${greeting()}, ${user?.username ?? ''}`}
      description="Packages will show up here."
      actions={
        <Button icon={<LogOut />} onClick={logout}>
          Sign out
        </Button>
      }
    />
  )
}
