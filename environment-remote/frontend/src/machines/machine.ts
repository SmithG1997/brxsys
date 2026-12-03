/** A host key as the backend shows it. */
export type HostKey = {
  /** e.g. `ssh-ed25519`. */
  algorithm: string
  /** `SHA256:...`, as `ssh-keygen -l` shows it. */
  fingerprint: string
  /** OpenSSH's format, to accept it by. */
  key: string
}

export type Auth = 'password' | 'key' | 'vault'

export type MachineStatus = 'connecting' | 'ready' | 'unavailable' | 'host_key_changed'

/** A machine as its page shows it. The credentials never come back from the backend. */
export type Machine = {
  name: string
  host: string
  port: number
  username: string
  auth: Auth
  vault_entry: string | null
  status: MachineStatus
  /** Why it's unavailable. */
  reason: string | null
  host_key: HostKey | null
  /** The key it shows now, when that isn't the accepted one. */
  presented_key: HostKey | null
  os: string | null
  /** Whether the SSH user is root (else it uses sudo); known once it's connected. */
  root: boolean | null
  env_file: string | null
  brx_url: string
  connections: number
  channels: number
  created_at: string
}

/** What the vault offers, when it's installed. */
export type VaultView = {
  package: string | null
  entries: { name: string; description: string; fields: { name: string; kind: string }[] }[]
  error: string | null
}

/** The fields a vault entry needs to sign in with. */
export const VAULT_FIELDS = ['password', 'private_key']

/** `dev@box.lan` or `dev@box.lan:2222`. */
export function addressOf(machine: Pick<Machine, 'username' | 'host' | 'port'>) {
  const host = machine.host.includes(':') ? `[${machine.host}]` : machine.host
  return `${machine.username}@${host}${machine.port === 22 ? '' : `:${machine.port}`}`
}

export const AUTH_LABELS: Record<Auth, string> = {
  password: 'Password',
  key: 'Private key',
  vault: 'Vault entry',
}
