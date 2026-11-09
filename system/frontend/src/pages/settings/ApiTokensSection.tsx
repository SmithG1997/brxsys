import {
  Banner,
  Button,
  Card,
  CardHeader,
  CopyField,
  EmptyState,
  Field,
  IconCircle,
  Input,
  List,
  ListItem,
  Modal,
  Stack,
  formatTimeAgo,
  useToast,
} from '@brxsys/ui-kit'
import { KeyRound, Plus, Trash2 } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState, type FormEvent } from 'react'
import { useAuth } from '../../auth/AuthContext'

type ApiToken = {
  id: number
  name: string
  /** The token's last characters. */
  hint: string
  created_at: string
  last_used_at: string | null
}

/** Tokens start with this, see `auth/api_tokens.rs`. */
const TOKEN_PREFIX = 'bxu_'

export function ApiTokensSection() {
  const { authFetch } = useAuth()
  const [tokens, setTokens] = useState<ApiToken[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [reloads, setReloads] = useState(0)
  const reload = useCallback(() => setReloads((count) => count + 1), [])
  // A new key per opening, so the dialog starts empty and the previous token is gone.
  const [create, setCreate] = useState({ key: 0, open: false })
  const openCreate = () => setCreate(({ key }) => ({ key: key + 1, open: true }))
  // The token stays set while the dialog closes, so its text doesn't change under it.
  const [revoking, setRevoking] = useState<{ token: ApiToken; open: boolean } | null>(null)

  useEffect(() => {
    let cancelled = false
    authFetch<ApiToken[]>('/api/tokens').then(
      (list) => {
        if (cancelled) return
        setTokens(list)
        setLoadError(null)
      },
      (err: unknown) => {
        if (!cancelled) setLoadError(err instanceof Error ? err.message : String(err))
      },
    )
    return () => {
      cancelled = true
    }
  }, [authFetch, reloads])

  return (
    <>
      <Card>
        <CardHeader
          title="API tokens"
          description="A token acts as you."
          actions={
            <Button variant="primary" icon={<Plus />} onClick={openCreate}>
              New token
            </Button>
          }
        />
        {loadError && <Banner title="Couldn't load the tokens">{loadError}</Banner>}
        {tokens === null && !loadError && (
          <div className="settings-loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {tokens?.length === 0 && <EmptyState icon={<KeyRound />} title="No tokens yet" />}
        {tokens && tokens.length > 0 && (
          <List>
            {tokens.map((token) => (
              <ListItem
                key={token.id}
                leading={
                  <IconCircle size={36}>
                    <KeyRound />
                  </IconCircle>
                }
                title={token.name}
                description={<span className="bx-mono">{`${TOKEN_PREFIX}••••••${token.hint}`}</span>}
                meta={
                  token.last_used_at ? `used ${formatTimeAgo(token.last_used_at)}` : 'never used'
                }
                actions={
                  <Button
                    size="sm"
                    variant="soft-danger"
                    onClick={() => setRevoking({ token, open: true })}
                  >
                    Revoke…
                  </Button>
                }
              />
            ))}
          </List>
        )}
      </Card>

      <CreateTokenModal
        key={create.key}
        open={create.open}
        onClose={() => setCreate(({ key }) => ({ key, open: false }))}
        onCreated={reload}
      />

      {revoking && (
        <RevokeTokenModal
          token={revoking.token}
          open={revoking.open}
          onClose={() => setRevoking({ ...revoking, open: false })}
          onRevoked={reload}
        />
      )}
    </>
  )
}

function CreateTokenModal({
  open,
  onClose,
  onCreated,
}: {
  open: boolean
  onClose: () => void
  onCreated: () => void
}) {
  const { authFetch } = useAuth()
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [created, setCreated] = useState<string | null>(null)

  const close = () => {
    if (!busy) onClose()
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    setBusy(true)
    setError(null)
    try {
      const result = await authFetch<ApiToken & { token: string }>('/api/tokens', {
        method: 'POST',
        body: { name },
      })
      setCreated(result.token)
      onCreated()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(false)
    }
  }

  if (created) {
    return (
      <Modal
        open={open}
        onClose={close}
        icon={<KeyRound />}
        tone="green"
        title="Token created"
        description="Copy it now. It's shown only once."
        actions={
          <Button variant="primary" onClick={close}>
            Done
          </Button>
        }
      >
        <CopyField value={created} />
      </Modal>
    )
  }

  return (
    <Modal
      open={open}
      onClose={close}
      icon={<KeyRound />}
      title="New token"
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="primary"
            type="submit"
            form="create-token"
            loading={busy}
            disabled={!name.trim()}
          >
            Create
          </Button>
        </>
      }
    >
      <form id="create-token" onSubmit={(event) => void submit(event)}>
        <Stack gap={4}>
          <Field label="Name">
            <Input
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="e.g. dev laptop"
              maxLength={64}
              disabled={busy}
              autoFocus
            />
          </Field>
          {error && <Banner title="Couldn't create the token">{error}</Banner>}
        </Stack>
      </form>
    </Modal>
  )
}

function RevokeTokenModal({
  token,
  open,
  onClose,
  onRevoked,
}: {
  token: ApiToken
  open: boolean
  onClose: () => void
  onRevoked: () => void
}) {
  const { authFetch } = useAuth()
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const close = () => {
    if (busy) return
    setError(null)
    onClose()
  }

  const revoke = async () => {
    setBusy(true)
    setError(null)
    try {
      await authFetch(`/api/tokens/${token.id}`, { method: 'DELETE' })
      toast({ message: `${token.name} revoked` })
      onClose()
      onRevoked()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open={open}
      onClose={close}
      icon={<Trash2 />}
      tone="rose"
      title={`Revoke ${token.name}?`}
      description="Anything using it loses access."
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="danger" loading={busy} onClick={() => void revoke()}>
            Revoke
          </Button>
        </>
      }
    >
      {error && <Banner title="Couldn't revoke">{error}</Banner>}
    </Modal>
  )
}
