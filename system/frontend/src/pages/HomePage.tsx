import { useAuth } from '../auth/AuthContext'

export function HomePage() {
  const { user, logout } = useAuth()

  return (
    <main>
      <h1>brxsys</h1>
      <p>
        Signed in as <strong>{user?.username}</strong>
      </p>
      <button type="button" onClick={logout}>
        Sign out
      </button>
    </main>
  )
}
