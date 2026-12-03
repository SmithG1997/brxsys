import { Banner, Button, Checkbox, Chip, ChipGroup, Field, Input, Select, Textarea } from '@brxsys/ui-kit'
import { KeyRound } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type ChangeEvent, type FormEvent } from 'react'
import { api, errorMessage } from '../api'
import { framed, reportHeight, tellCore } from '../messages'
import { VAULT_FIELDS, type Auth, type HostKey, type VaultView } from './machine'

/** As the provider API's `valid_name`: the backend (and the core) check it too. */
const NAME = /^[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$/

/** Where the machine is: its host key is shown for this, and asked again when it changes. */
type Where = { host: string; port: number }

/**
 * The form that adds a machine (`/create`): step 2 of the environment core's *New environment*
 * modal, in its iframe. The user gives where the machine is, accepts the host key it shows, and
 * gives the credentials; the backend then checks everything the machine needs to work fully
 * before it's added, and says what failed if it can't be, by the buttons. The modal has its own
 * Cancel: this form shows one only when it's opened on its own.
 */
export function CreateForm() {
  const [name, setName] = useState('')
  const [host, setHost] = useState('')
  const [port, setPort] = useState(22)
  const [username, setUsername] = useState('root')
  const [scanned, setScanned] = useState<{ where: Where; key: HostKey } | null>(null)
  const [trusted, setTrusted] = useState(false)
  const [auth, setAuth] = useState<Auth>('password')
  const [password, setPassword] = useState('')
  const [privateKey, setPrivateKey] = useState('')
  const [passphrase, setPassphrase] = useState('')
  const [entry, setEntry] = useState('')
  const [vault, setVault] = useState<VaultView | null>(null)
  const [busy, setBusy] = useState<'scan' | 'add' | null>(null)
  const [error, setError] = useState<{ title: string; message: string } | null>(null)
  const errorRef = useRef<HTMLDivElement>(null)

  useEffect(reportHeight, [])
  // The error is by the buttons, which may be below what the core's modal shows.
  useEffect(() => {
    if (error) errorRef.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
  }, [error])
  useEffect(() => {
    // Without the vault, credentials are kept here; the form works the same.
    api<VaultView>('vault').then(setVault, () => setVault(null))
  }, [])

  const trimmed = name.trim()
  const nameError =
    name !== '' && !NAME.test(trimmed)
      ? 'Up to 63 lowercase letters, digits and dashes, starting with a letter and not ending with a dash.'
      : undefined
  const where: Where = { host: host.trim(), port }
  // A key shown for another host or port isn't this machine's.
  const key = scanned && scanned.where.host === where.host && scanned.where.port === where.port ? scanned.key : null
  const entries = vault?.entries.filter((entry) => entry.fields.some((field) => VAULT_FIELDS.includes(field.name)))
  const vaultEntry = entries?.some((candidate) => candidate.name === entry) ? entry : (entries?.[0]?.name ?? '')

  const scan = async () => {
    if (!where.host || !(port >= 1 && port <= 65535)) return
    setBusy('scan')
    setError(null)
    try {
      const shown = await api<HostKey>('scan', { method: 'POST', body: where })
      setScanned({ where, key: shown })
      setTrusted(false)
    } catch (err) {
      setError({ title: "Couldn't reach it", message: errorMessage(err) })
    } finally {
      setBusy(null)
    }
  }

  const credentials = () => {
    if (auth === 'password') return { method: 'password', password }
    if (auth === 'key') return { method: 'key', private_key: privateKey, passphrase: passphrase || undefined }
    return { method: 'vault', entry: vaultEntry }
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (nameError) return
    if (!key) {
      await scan()
      return
    }
    if (!trusted) return
    setBusy('add')
    setError(null)
    try {
      // Listed as soon as this answers, as the core needs before `created`.
      await api('machines', {
        method: 'POST',
        body: { name: trimmed, ...where, username: username.trim(), host_key: key.key, credentials: credentials() },
      })
      tellCore({ type: 'brxsys-environment:created', name: trimmed })
    } catch (err) {
      setError({ title: "Couldn't add it", message: errorMessage(err) })
      setBusy(null)
    }
  }

  const loadKeyFile = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0]
    event.target.value = ''
    if (!file) return
    file.text().then(setPrivateKey, (err: unknown) =>
      setError({ title: "Couldn't read the file", message: errorMessage(err) }),
    )
  }

  const credentialsReady =
    auth === 'password' ? password !== '' : auth === 'key' ? privateKey.trim() !== '' : vaultEntry !== ''

  return (
    <form className="create-form" onSubmit={(event) => void submit(event)}>
      <Field label="Name" hint={nameError ? undefined : 'Lowercase letters, digits and dashes.'} error={nameError}>
        <Input
          value={name}
          onChange={(event) => setName(event.target.value)}
          placeholder="build-box"
          required
          autoFocus
          autoComplete="off"
          spellCheck={false}
        />
      </Field>
      <div className="create-form-where">
        <Field label="Host">
          <Input
            value={host}
            onChange={(event) => setHost(event.target.value)}
            placeholder="10.0.0.5 or box.lan"
            required
            autoComplete="off"
            spellCheck={false}
          />
        </Field>
        <Field label="Port">
          <Input
            type="number"
            min={1}
            max={65535}
            value={Number.isNaN(port) ? '' : port}
            onChange={(event) => setPort(event.target.valueAsNumber)}
            required
          />
        </Field>
      </div>
      <Field label="User" hint="Root, or a user with passwordless sudo: the machine works like a VM.">
        <Input
          value={username}
          onChange={(event) => setUsername(event.target.value)}
          required
          autoComplete="off"
          spellCheck={false}
        />
      </Field>

      {key ? (
        <div className="host-key">
          <div className="host-key-head">
            <KeyRound aria-hidden />
            <span>Host key ({key.algorithm})</span>
          </div>
          <code className="host-key-fingerprint">{key.fingerprint}</code>
          <p className="bx-field-hint create-form-note">
            Compare it with <code>ssh-keygen -lf /etc/ssh/ssh_host_*_key.pub</code> on the machine. If it changes later,
            the machine isn't connected to until you accept the new one.
          </p>
          <Checkbox
            label="This is the machine's key"
            checked={trusted}
            onChange={(event) => setTrusted(event.target.checked)}
          />
        </div>
      ) : (
        <p className="bx-field-hint create-form-note">
          Next, the machine's host key is shown, to accept it before the credentials are sent.
        </p>
      )}

      {key && (
        <>
          {/* Not a Field: its label element would label the first chip. */}
          <div className="bx-field">
            <span className="bx-field-label" id="auth-methods">
              Sign in with
            </span>
            <ChipGroup aria-labelledby="auth-methods">
              {(['password', 'key', ...(vault?.package ? ['vault' as const] : [])] as Auth[]).map((method) => (
                <Chip key={method} selected={auth === method} onClick={() => setAuth(method)}>
                  {method === 'password' ? 'Password' : method === 'key' ? 'Private key' : 'Vault entry'}
                </Chip>
              ))}
            </ChipGroup>
          </div>
          {auth === 'password' && (
            <Field label="Password" hint="Kept here, encrypted, and never shown again.">
              <Input
                type="password"
                value={password}
                onChange={(event) => setPassword(event.target.value)}
                autoComplete="new-password"
              />
            </Field>
          )}
          {auth === 'key' && (
            <>
              <Field label="Private key" hint="OpenSSH or PEM. Kept here, encrypted, and never shown again.">
                <Textarea
                  className="private-key"
                  value={privateKey}
                  onChange={(event) => setPrivateKey(event.target.value)}
                  placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"
                  rows={4}
                  spellCheck={false}
                  autoComplete="off"
                />
              </Field>
              <label className="key-file">
                <input type="file" onChange={loadKeyFile} />
                <span className="bx-button bx-button--sm">Load a key file</span>
              </label>
              <Field label="Passphrase" hint="If the key has one.">
                <Input
                  type="password"
                  value={passphrase}
                  onChange={(event) => setPassphrase(event.target.value)}
                  autoComplete="new-password"
                />
              </Field>
            </>
          )}
          {auth === 'vault' && vault && (
            <Field
              label="Vault entry"
              hint={
                <>
                  A shared entry with a <code>password</code>, or a <code>private_key</code> (and maybe a{' '}
                  <code>passphrase</code>) field, read each time it connects. To keep these credentials in the vault,
                  add such an entry there and pick it here.
                </>
              }
              error={vault.error ?? (entries?.length === 0 ? 'The vault has no shared entry like that yet.' : undefined)}
            >
              <Select value={vaultEntry} onChange={(event) => setEntry(event.target.value)} disabled={!entries?.length}>
                {entries?.map((candidate) => (
                  <option key={candidate.name} value={candidate.name}>
                    {candidate.name}
                  </option>
                ))}
              </Select>
            </Field>
          )}
        </>
      )}

      {busy === 'add' && (
        <p className="bx-field-hint create-form-note" role="status">
          Checking the machine: signing in, sudo, the forward for BRX_URL, and BRX_URL reaching brx…
        </p>
      )}
      {error && (
        <div ref={errorRef} role="alert">
          <Banner title={error.title}>{error.message}</Banner>
        </div>
      )}
      <div className="create-form-actions">
        {!framed && (
          <Button variant="ghost" disabled={busy === 'add'} onClick={() => window.history.back()}>
            Cancel
          </Button>
        )}
        {key ? (
          <Button variant="primary" type="submit" loading={busy === 'add'} disabled={!trusted || !credentialsReady}>
            Add machine
          </Button>
        ) : (
          <Button variant="primary" type="submit" loading={busy === 'scan'}>
            Show host key
          </Button>
        )}
      </div>
    </form>
  )
}
