import { Banner, Button, Card, CardHeader, Code, Field, Input, Pill, Stack } from '@brxsys/ui-kit'
import { useCallback, useEffect, useState } from 'react'
import { session } from './session'

type Account = { signed_in: boolean }

async function request<T>(init?: RequestInit): Promise<T> {
  const response = await session.fetch('api/account', init)
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `request failed (${response.status})`)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}

/** The provider has only a settings page (`/settings`), which the system shows in its settings:
 * the Claude account it answers with. */
export default function App() {
  const [account, setAccount] = useState<Account | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [token, setToken] = useState('')
  const [busy, setBusy] = useState<'saving' | 'signing-out' | null>(null)

  const load = useCallback(
    () =>
      request<Account>().then(setAccount, (err: unknown) =>
        setError(err instanceof Error ? err.message : String(err)),
      ),
    [],
  )
  useEffect(() => void load(), [load])

  const change = async (kind: 'saving' | 'signing-out', init: RequestInit) => {
    setBusy(kind)
    setError(null)
    try {
      await request<void>(init)
      setToken('')
      await load()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(null)
    }
  }

  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      <Card>
        <CardHeader
          title="Account"
          aside={
            account &&
            (account.signed_in ? (
              <Pill tone="green" dot>
                Signed in
              </Pill>
            ) : (
              <Pill dot>Not signed in</Pill>
            ))
          }
          actions={
            account?.signed_in && (
              <Button
                size="sm"
                variant="soft-danger"
                loading={busy === 'signing-out'}
                disabled={busy !== null}
                onClick={() => void change('signing-out', { method: 'DELETE' })}
              >
                Sign out
              </Button>
            )
          }
        />
        <form
          onSubmit={(event) => {
            event.preventDefault()
            void change('saving', {
              method: 'PUT',
              headers: { 'content-type': 'application/json' },
              body: JSON.stringify({ token: token.trim() }),
            })
          }}
        >
          <Stack gap={4}>
            {error && <Banner title="Couldn't sign in">{error}</Banner>}
            <Field
              label={account?.signed_in ? 'Replace the token' : 'Token'}
              hint={
                <>
                  Run <Code className="copyable">claude setup-token</Code> and paste the token it prints.
                </>
              }
            >
              <Input
                type="password"
                mono
                autoComplete="off"
                value={token}
                disabled={busy !== null}
                onChange={(event) => setToken(event.target.value)}
              />
            </Field>
            <div>
              <Button
                type="submit"
                variant="primary"
                loading={busy === 'saving'}
                disabled={busy !== null || !token.trim()}
              >
                {busy === 'saving' ? 'Checking…' : 'Save'}
              </Button>
            </div>
          </Stack>
        </form>
      </Card>
    </div>
  )
}
