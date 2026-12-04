import {
  Banner,
  Button,
  Card,
  CardHeader,
  EmptyState,
  Field,
  IconButton,
  IconCircle,
  Input,
  List,
  ListItem,
  Modal,
  Pill,
  Stack,
  formatTimeAgo,
  useToast,
} from '@brxsys/ui-kit'
import { Bell, BellRing, Monitor, Pencil, Send, Smartphone, Trash2 } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState, type FormEvent } from 'react'
import { ApiError } from '../../api'
import { useAuth } from '../../auth/AuthContext'
import { currentSubscription, pushSupported, subscribe } from '../../push'

type Device = {
  id: number
  endpoint: string
  name: string
  created_at: string
  last_used_at: string | null
}

type SendResult = { delivered: number; failed: number }

/** As in `notifications/devices.rs`. */
const MAX_NAME_LEN = 64

function permissionNow(): NotificationPermission | null {
  return 'Notification' in window ? Notification.permission : null
}

function message(err: unknown) {
  return err instanceof Error ? err.message : String(err)
}

export function NotificationsSection() {
  const { authFetch } = useAuth()
  const toast = useToast()
  const supported = pushSupported()
  const [permission, setPermission] = useState(permissionNow)
  const [devices, setDevices] = useState<Device[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [reloads, setReloads] = useState(0)
  const reload = useCallback(() => setReloads((count) => count + 1), [])
  /** This browser's subscription endpoint; undefined until it's known. */
  const [endpoint, setEndpoint] = useState<string | null | undefined>(supported ? undefined : null)
  const [enabling, setEnabling] = useState(false)
  const [enableError, setEnableError] = useState<string | null>(null)
  const [sending, setSending] = useState(false)
  const [renaming, setRenaming] = useState<{ device: Device; open: boolean } | null>(null)
  const [removing, setRemoving] = useState<{ device: Device; open: boolean } | null>(null)

  useEffect(() => {
    let cancelled = false
    authFetch<Device[]>('/api/notifications/devices').then(
      (list) => {
        if (cancelled) return
        setDevices(list)
        setLoadError(null)
      },
      (err: unknown) => {
        if (!cancelled) setLoadError(message(err))
      },
    )
    if (supported) {
      currentSubscription().then(
        (subscription) => {
          if (!cancelled) setEndpoint(subscription?.endpoint ?? null)
        },
        () => {
          if (!cancelled) setEndpoint(null)
        },
      )
    }
    return () => {
      cancelled = true
    }
  }, [authFetch, supported, reloads])

  // The permission can change in the browser's site settings while the page is open.
  useEffect(() => {
    if (!('permissions' in navigator)) return
    let status: PermissionStatus | null = null
    const update = () => setPermission(permissionNow())
    navigator.permissions.query({ name: 'notifications' }).then(
      (result) => {
        status = result
        status.addEventListener('change', update)
      },
      () => {},
    )
    return () => status?.removeEventListener('change', update)
  }, [])

  const thisDevice = devices?.find((device) => endpoint && device.endpoint === endpoint) ?? null

  const enable = async () => {
    setEnabling(true)
    setEnableError(null)
    try {
      const result = await Notification.requestPermission()
      setPermission(result)
      if (result !== 'granted') return
      const { public_key } = await authFetch<{ public_key: string }>(
        '/api/notifications/vapid-key',
      )
      const subscription = await subscribe(public_key)
      await authFetch<Device>('/api/notifications/devices', {
        method: 'POST',
        body: subscription.toJSON(),
      })
      setEndpoint(subscription.endpoint)
      toast({ message: 'Notifications are on for this device', tone: 'green' })
      reload()
    } catch (err) {
      setEnableError(message(err))
    } finally {
      setEnabling(false)
    }
  }

  const sendTest = async () => {
    setSending(true)
    try {
      const result = await authFetch<SendResult>('/api/notifications', {
        method: 'POST',
        body: {
          title: 'Test notification',
          body: 'Notifications from brxsys arrive here.',
          url: '/settings/notifications',
          tag: 'brxsys-test',
        },
      })
      toast(sentToast(result))
      // Last used changes, and devices the push service has forgotten are gone.
      reload()
    } catch (err) {
      toast({ message: `Couldn't send: ${message(err)}`, tone: 'rose' })
    } finally {
      setSending(false)
    }
  }

  const canEnable = supported && permission !== 'denied' && endpoint !== undefined && !thisDevice

  return (
    <>
      <Card>
        <CardHeader
          title="Notifications"
          description="Get notifications from brxsys on your phones and computers, also while it's closed."
          actions={
            <div className="notifications-actions">
              {devices && devices.length > 0 && (
                <Button icon={<Send />} loading={sending} onClick={() => void sendTest()}>
                  Send test
                </Button>
              )}
              {canEnable && devices !== null && (
                <Button
                  variant="primary"
                  icon={<BellRing />}
                  loading={enabling}
                  onClick={() => void enable()}
                >
                  Enable on this device
                </Button>
              )}
            </div>
          }
        />
        {!supported && (
          <Banner tone="peach" title="This browser can't get push notifications">
            Use a browser with Web Push (Chrome, Edge, Firefox, Safari). On an iPhone or iPad, add
            brxsys to the Home Screen and open it from there.
          </Banner>
        )}
        {supported && permission === 'denied' && (
          <Banner tone="peach" title="Notifications are blocked for this site">
            Allow them in the browser's site settings (the icon next to the address; in the
            installed app on Android: App info → Notifications), then reload this page.
          </Banner>
        )}
        {enableError && <Banner title="Couldn't enable notifications">{enableError}</Banner>}
        {loadError && <Banner title="Couldn't load the devices">{loadError}</Banner>}
        {devices === null && !loadError && (
          <div className="settings-loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {devices?.length === 0 && (
          <EmptyState
            icon={<Bell />}
            title="No devices yet"
            description="Enable notifications on each device you want them on."
          />
        )}
        {devices && devices.length > 0 && (
          <List aria-label="Devices">
            {devices.map((device) => (
              <ListItem
                key={device.id}
                leading={
                  <IconCircle size={36}>{isPhone(device.name) ? <Smartphone /> : <Monitor />}</IconCircle>
                }
                title={
                  <>
                    {device.name}
                    {device === thisDevice && <Pill tone="green">This device</Pill>}
                  </>
                }
                description={`Added ${formatTimeAgo(device.created_at)}`}
                meta={
                  device.last_used_at ? `used ${formatTimeAgo(device.last_used_at)}` : 'never used'
                }
                actions={
                  <>
                    <IconButton
                      size="sm"
                      variant="ghost"
                      label={`Rename ${device.name}`}
                      icon={<Pencil />}
                      onClick={() => setRenaming({ device, open: true })}
                    />
                    <IconButton
                      size="sm"
                      variant="ghost"
                      label={`Remove ${device.name}`}
                      icon={<Trash2 />}
                      onClick={() => setRemoving({ device, open: true })}
                    />
                  </>
                }
              />
            ))}
          </List>
        )}
      </Card>

      {renaming && (
        <RenameDeviceModal
          key={renaming.device.id}
          device={renaming.device}
          open={renaming.open}
          onClose={() => setRenaming({ ...renaming, open: false })}
          onRenamed={reload}
        />
      )}

      {removing && (
        <RemoveDeviceModal
          device={removing.device}
          thisDevice={removing.device === thisDevice}
          open={removing.open}
          onClose={() => setRemoving({ ...removing, open: false })}
          onRemoved={reload}
        />
      )}
    </>
  )
}

/** Names come from the browser's user agent (`Chrome on Android`) unless renamed. */
function isPhone(name: string) {
  return /android|iphone|ipad|mobile|phone/i.test(name)
}

function sentToast({ delivered, failed }: SendResult): {
  message: string
  tone?: 'green' | 'rose'
} {
  const devices = (count: number) => `${count} device${count === 1 ? '' : 's'}`
  if (delivered === 0 && failed === 0) return { message: 'No devices to send to' }
  if (failed === 0) return { message: `Sent to ${devices(delivered)}`, tone: 'green' }
  if (delivered === 0) return { message: `Couldn't reach ${devices(failed)}`, tone: 'rose' }
  return { message: `Sent to ${devices(delivered)}; ${failed} failed`, tone: 'rose' }
}

function RenameDeviceModal({
  device,
  open,
  onClose,
  onRenamed,
}: {
  device: Device
  open: boolean
  onClose: () => void
  onRenamed: () => void
}) {
  const { authFetch } = useAuth()
  const [name, setName] = useState(device.name)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const close = () => {
    if (!busy) onClose()
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy || !name.trim()) return
    setBusy(true)
    setError(null)
    try {
      await authFetch(`/api/notifications/devices/${device.id}`, {
        method: 'PATCH',
        body: { name },
      })
      onClose()
      onRenamed()
    } catch (err) {
      setError(message(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open={open}
      onClose={close}
      icon={<Pencil />}
      title="Rename device"
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="primary"
            type="submit"
            form="rename-device"
            loading={busy}
            disabled={!name.trim()}
          >
            Save
          </Button>
        </>
      }
    >
      <form id="rename-device" onSubmit={(event) => void submit(event)}>
        <Stack gap={4}>
          <Field label="Name">
            <Input
              value={name}
              onChange={(event) => setName(event.target.value)}
              maxLength={MAX_NAME_LEN}
              disabled={busy}
              autoFocus
            />
          </Field>
          {error && <Banner title="Couldn't rename the device">{error}</Banner>}
        </Stack>
      </form>
    </Modal>
  )
}

function RemoveDeviceModal({
  device,
  thisDevice,
  open,
  onClose,
  onRemoved,
}: {
  device: Device
  thisDevice: boolean
  open: boolean
  onClose: () => void
  onRemoved: () => void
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

  const remove = async () => {
    setBusy(true)
    setError(null)
    try {
      await authFetch(`/api/notifications/devices/${device.id}`, { method: 'DELETE' }).catch(
        (err: unknown) => {
          // Already removed, e.g. from another device.
          if (!(err instanceof ApiError && err.status === 404)) throw err
        },
      )
      if (thisDevice) {
        // The device is gone either way; the browser's subscription is only cleanup.
        const subscription = await currentSubscription().catch(() => null)
        if (subscription?.endpoint === device.endpoint) {
          await subscription.unsubscribe().catch(() => false)
        }
      }
      toast({ message: `${device.name} removed` })
      onClose()
      onRemoved()
    } catch (err) {
      setError(message(err))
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
      title={`Remove ${device.name}?`}
      description={
        thisDevice
          ? "This device gets no more notifications until it's enabled again."
          : 'It gets no more notifications.'
      }
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="danger" loading={busy} onClick={() => void remove()}>
            Remove
          </Button>
        </>
      }
    >
      {error && <Banner title="Couldn't remove the device">{error}</Banner>}
    </Modal>
  )
}
