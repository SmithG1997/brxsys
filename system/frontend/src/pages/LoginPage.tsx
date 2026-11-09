import { useState, type FormEvent } from 'react'
import { Banner, BrandMark, Button, Card, Field, Input } from '@brxsys/ui-kit'
import { useAuth } from '../auth/AuthContext'

export function LoginPage() {
  const { login } = useAuth()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [pending, setPending] = useState(false)

  const onSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    setPending(true)
    setError(null)
    try {
      await login(username, password)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
      setPending(false)
    }
  }

  return (
    <main className="login">
      <div className="login-intro">
        <BrandMark size={48} />
        <h1 className="bx-h1">Welcome back</h1>
        <p className="bx-lead">Sign in to your brxsys system.</p>
      </div>
      <Card className="login-card">
        <form onSubmit={onSubmit}>
          <Field label="Username">
            <Input
              name="username"
              autoComplete="username"
              required
              autoFocus
              value={username}
              onChange={(e) => setUsername(e.target.value)}
            />
          </Field>
          <Field label="Password">
            <Input
              name="password"
              type="password"
              autoComplete="current-password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </Field>
          {error && <Banner title="Couldn't sign in">{error}</Banner>}
          <Button type="submit" variant="primary" block loading={pending}>
            {pending ? 'Signing in…' : 'Sign in'}
          </Button>
        </form>
      </Card>
      <p className="login-footer bx-caption">brxsys system</p>
    </main>
  )
}
