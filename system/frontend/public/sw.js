// brxsys's service worker: shows push notifications and opens brxsys when one is tapped.
// It has no fetch handler on purpose: it isn't an offline cache, every page and API call goes to
// the network as without it. Plain JS served as is from public/ (scope /), so it stays small.
// The shell registers it (src/push.ts) and talks to it with these messages:
// - page → worker `{ type: 'brxsys:token', token }`: the signed-in user's token (or null), kept in
//   IndexedDB so a renewed subscription can be registered again without an open page.
// - worker → page `{ type: 'brxsys:navigate', url }`: a tapped notification's in-app URL.
// - worker → page `{ type: 'brxsys:notification' }`: a push arrived, so the notification center
//   can refresh without waiting for its next poll.

const ICON = '/icon-192.png'
const DB_NAME = 'brxsys-sw'
const STORE = 'kv'

self.addEventListener('install', () => {
  // Nothing is cached, so a new version can take over at once.
  self.skipWaiting()
})

self.addEventListener('activate', (event) => {
  event.waitUntil(self.clients.claim())
})

self.addEventListener('message', (event) => {
  const data = event.data
  if (data && data.type === 'brxsys:token') {
    const token = typeof data.token === 'string' && data.token ? data.token : null
    event.waitUntil(setStored('token', token).catch(() => {}))
  }
})

// The payload is `{title, body, url, tag}` (POST /api/notifications); anything else is shown as
// plain text so a push is never dropped silently.
self.addEventListener('push', (event) => {
  let payload = {}
  if (event.data) {
    try {
      payload = event.data.json() ?? {}
    } catch {
      payload = { body: event.data.text() }
    }
  }
  const title = typeof payload.title === 'string' && payload.title ? payload.title : 'brxsys'
  const options = {
    icon: ICON,
    data: { url: typeof payload.url === 'string' ? payload.url : null },
  }
  if (typeof payload.body === 'string') options.body = payload.body
  if (typeof payload.tag === 'string' && payload.tag) {
    // Replaces an earlier notification with the same tag, and still alerts.
    options.tag = payload.tag
    options.renotify = true
  }
  event.waitUntil(
    Promise.all([self.registration.showNotification(title, options), announce()]),
  )
})

/** Tells the open shell windows that a notification arrived. */
async function announce() {
  try {
    for (const client of await shellWindows()) client.postMessage({ type: 'brxsys:notification' })
  } catch (err) {
    // Showing the notification matters more: the windows still poll.
    console.warn('brxsys: telling the open windows about a push failed', err)
  }
}

self.addEventListener('notificationclick', (event) => {
  event.notification.close()
  event.waitUntil(openUrl(event.notification.data && event.notification.data.url))
})

self.addEventListener('pushsubscriptionchange', (event) => {
  event.waitUntil(
    resubscribe(event.oldSubscription, event.newSubscription).catch((err) =>
      console.warn('brxsys: re-subscribing for push failed', err),
    ),
  )
})

/** Focuses a brxsys window and shows `url` in it, or opens a new window. */
async function openUrl(url) {
  let target
  try {
    target = new URL(url || '/', self.location.origin)
  } catch {
    target = new URL('/', self.location.origin)
  }
  if (target.protocol !== 'https:' && target.protocol !== 'http:') {
    target = new URL('/', self.location.origin)
  }
  if (target.origin !== self.location.origin) {
    return self.clients.openWindow(target.href)
  }
  const path = target.pathname + target.search + target.hash
  const shells = await shellWindows()
  const client = shells.find((client) => client.focused) ?? shells[0]
  if (!client) return self.clients.openWindow(path)
  const focused = await client.focus().catch(() => client)
  // Without a URL the notification only brings brxsys to the front.
  if (url) (focused ?? client).postMessage({ type: 'brxsys:navigate', url: path })
}

/** The shell's own windows: not package iframes, nor a package opened on its own under /pkg/. */
async function shellWindows() {
  const windows = await self.clients.matchAll({ type: 'window', includeUncontrolled: true })
  return windows.filter(
    (client) =>
      client.frameType !== 'nested' && !new URL(client.url).pathname.startsWith('/pkg/'),
  )
}

/**
 * The browser renewed (or dropped) the subscription: subscribe again if needed and register the
 * new one in place of the old device, keeping its name. A device the user removed stays removed.
 */
async function resubscribe(oldSubscription, newSubscription) {
  const token = await getStored('token')
  if (!token) return
  const api = (path, options = {}) =>
    fetch(path, {
      ...options,
      headers: {
        Authorization: `Bearer ${token}`,
        ...(options.body ? { 'Content-Type': 'application/json' } : {}),
      },
    }).then((response) => {
      if (!response.ok) throw new Error(`${path}: HTTP ${response.status}`)
      return response.status === 204 ? null : response.json()
    })

  let old = null
  if (oldSubscription) {
    const devices = await api('/api/notifications/devices')
    old = devices.find((device) => device.endpoint === oldSubscription.endpoint) ?? null
    if (!old) return
  }

  let subscription = newSubscription ?? (await self.registration.pushManager.getSubscription())
  if (!subscription) {
    const { public_key: key } = await api('/api/notifications/vapid-key')
    subscription = await self.registration.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: base64UrlToBytes(key),
    })
  }
  const body = { ...subscription.toJSON() }
  if (old) body.name = old.name
  await api('/api/notifications/devices', { method: 'POST', body: JSON.stringify(body) })
  if (old && old.endpoint !== subscription.endpoint) {
    await api(`/api/notifications/devices/${old.id}`, { method: 'DELETE' })
  }
}

function base64UrlToBytes(value) {
  const base64 = value.replace(/-/g, '+').replace(/_/g, '/')
  const binary = atob(base64 + '='.repeat((4 - (base64.length % 4)) % 4))
  return Uint8Array.from(binary, (char) => char.charCodeAt(0))
}

function openDb() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, 1)
    request.onupgradeneeded = () => request.result.createObjectStore(STORE)
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error)
  })
}

async function getStored(key) {
  const db = await openDb()
  try {
    return await new Promise((resolve, reject) => {
      const request = db.transaction(STORE).objectStore(STORE).get(key)
      request.onsuccess = () => resolve(request.result ?? null)
      request.onerror = () => reject(request.error)
    })
  } finally {
    db.close()
  }
}

async function setStored(key, value) {
  const db = await openDb()
  try {
    await new Promise((resolve, reject) => {
      const tx = db.transaction(STORE, 'readwrite')
      if (value === null) tx.objectStore(STORE).delete(key)
      else tx.objectStore(STORE).put(value, key)
      tx.oncomplete = () => resolve()
      tx.onerror = () => reject(tx.error)
    })
  } finally {
    db.close()
  }
}
