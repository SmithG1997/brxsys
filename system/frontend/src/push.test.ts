import { describe, expect, it, vi } from 'vitest'
import workerSource from '../public/sw.js?raw'
import { base64UrlToBytes, isNotificationMessage, navigateMessageUrl, sameKey } from './push'

describe('navigateMessageUrl', () => {
  it('takes paths on this origin', () => {
    expect(navigateMessageUrl({ type: 'brxsys:navigate', url: '/pages/kanban/#task-1' })).toBe(
      '/pages/kanban/#task-1',
    )
    expect(navigateMessageUrl({ type: 'brxsys:navigate', url: '/settings/notifications?x=1' })).toBe(
      '/settings/notifications?x=1',
    )
  })

  it('refuses other messages and other origins', () => {
    for (const data of [
      null,
      'brxsys:navigate',
      { type: 'other', url: '/' },
      { type: 'brxsys:navigate' },
      { type: 'brxsys:navigate', url: 42 },
      { type: 'brxsys:navigate', url: 'https://evil.example/' },
      { type: 'brxsys:navigate', url: '//evil.example/' },
      { type: 'brxsys:navigate', url: '/\\evil.example/' },
      { type: 'brxsys:navigate', url: 'javascript:alert(1)' },
    ]) {
      expect(navigateMessageUrl(data)).toBeNull()
    }
  })
})

describe('isNotificationMessage', () => {
  it('knows the push-arrived message', () => {
    expect(isNotificationMessage({ type: 'brxsys:notification' })).toBe(true)
    for (const data of [null, 'brxsys:notification', { type: 'brxsys:navigate', url: '/' }, {}]) {
      expect(isNotificationMessage(data)).toBe(false)
    }
  })
})

describe('base64UrlToBytes', () => {
  it('decodes base64url with or without padding', () => {
    expect([...base64UrlToBytes('-_8')]).toEqual([0xfb, 0xff])
    expect([...base64UrlToBytes('-_8=')]).toEqual([0xfb, 0xff])
    expect([...base64UrlToBytes('AQID')]).toEqual([1, 2, 3])
    expect(base64UrlToBytes('')).toHaveLength(0)
  })
})

describe('sameKey', () => {
  it('compares a subscription key with ours', () => {
    const key = new Uint8Array([1, 2, 3])
    expect(sameKey(new Uint8Array([1, 2, 3]).buffer, key)).toBe(true)
    expect(sameKey(new Uint8Array([1, 2, 4]).buffer, key)).toBe(false)
    expect(sameKey(new Uint8Array([1, 2]).buffer, key)).toBe(false)
    expect(sameKey(null, key)).toBe(false)
    expect(sameKey(undefined, key)).toBe(false)
  })
})

// The service worker, run against a fake worker scope.

type Listener = (event: Record<string, unknown>) => void

type FakeClient = {
  url: string
  frameType: string
  focused: boolean
  focus: ReturnType<typeof vi.fn>
  postMessage: ReturnType<typeof vi.fn>
}

const ORIGIN = 'https://brx.example'

function loadWorker({ clients = [] as FakeClient[] } = {}) {
  const listeners = new Map<string, Listener>()
  const self = {
    location: new URL(`${ORIGIN}/sw.js`),
    addEventListener: (type: string, listener: Listener) => listeners.set(type, listener),
    skipWaiting: vi.fn(),
    registration: { showNotification: vi.fn(() => Promise.resolve()) },
    clients: {
      claim: vi.fn(() => Promise.resolve()),
      matchAll: vi.fn(() => Promise.resolve(clients)),
      openWindow: vi.fn(() => Promise.resolve(null)),
    },
  }
  new Function('self', workerSource)(self)

  /** Dispatches an event and waits for what it handed to `waitUntil`. */
  const dispatch = async (type: string, fields: Record<string, unknown>) => {
    const waits: Promise<unknown>[] = []
    listeners.get(type)!({ ...fields, waitUntil: (promise: Promise<unknown>) => waits.push(promise) })
    await Promise.all(waits)
  }
  return { self, listeners, dispatch }
}

function client(path: string, fields: Partial<FakeClient> = {}): FakeClient {
  const result: FakeClient = {
    url: `${ORIGIN}${path}`,
    frameType: 'top-level',
    focused: false,
    focus: vi.fn(() => Promise.resolve(result)),
    postMessage: vi.fn(),
    ...fields,
  }
  return result
}

const pushData = (value: unknown) => ({
  json: () => (typeof value === 'string' ? JSON.parse(value) : value),
  text: () => (typeof value === 'string' ? value : JSON.stringify(value)),
})

describe('sw.js', () => {
  it("has no fetch handler: it isn't an offline cache", () => {
    const { listeners } = loadWorker()
    expect(listeners.has('fetch')).toBe(false)
    expect([...listeners.keys()].sort()).toEqual([
      'activate',
      'install',
      'message',
      'notificationclick',
      'push',
      'pushsubscriptionchange',
    ])
  })

  it('shows a push as a notification', async () => {
    const { self, dispatch } = loadWorker()
    await dispatch('push', {
      data: pushData({ title: 'Done', body: 'Task #1 moved', url: '/pages/kanban/', tag: 't1' }),
    })
    expect(self.registration.showNotification).toHaveBeenCalledWith('Done', {
      body: 'Task #1 moved',
      icon: '/icon-192.png',
      tag: 't1',
      renotify: true,
      data: { url: '/pages/kanban/' },
    })
  })

  it('shows a push without the usual fields too', async () => {
    const { self, dispatch } = loadWorker()
    await dispatch('push', { data: pushData('not json') })
    await dispatch('push', { data: null })
    expect(self.registration.showNotification.mock.calls).toEqual([
      ['brxsys', { body: 'not json', icon: '/icon-192.png', data: { url: null } }],
      ['brxsys', { icon: '/icon-192.png', data: { url: null } }],
    ])
  })

  it('tells the open shell windows that a push arrived', async () => {
    const frame = client('/pkg/agent/', { frameType: 'nested' })
    const own = client('/pkg/kanban/')
    const shells = [client('/'), client('/pages/agent/#3')]
    const { self, dispatch } = loadWorker({ clients: [frame, own, ...shells] })
    await dispatch('push', { data: pushData({ title: 'Done' }) })
    expect(self.registration.showNotification).toHaveBeenCalled()
    for (const shell of shells) {
      expect(shell.postMessage).toHaveBeenCalledWith({ type: 'brxsys:notification' })
    }
    expect(frame.postMessage).not.toHaveBeenCalled()
    expect(own.postMessage).not.toHaveBeenCalled()
  })

  it("still shows the notification when the windows can't be listed", async () => {
    const { self, dispatch } = loadWorker()
    self.clients.matchAll.mockImplementation(() => Promise.reject(new Error('gone')))
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await dispatch('push', { data: pushData({ title: 'Done' }) })
    expect(self.registration.showNotification).toHaveBeenCalled()
    expect(warn).toHaveBeenCalled()
    warn.mockRestore()
  })

  const click = (url: string | null) => ({
    notification: { close: vi.fn(), data: { url } },
  })

  it('opens a tapped notification in the open shell window', async () => {
    const frame = client('/pkg/kanban/', { frameType: 'nested' })
    const shell = client('/settings/pages')
    const { self, dispatch } = loadWorker({ clients: [frame, shell] })
    const event = click('/pages/kanban/#task-7')
    await dispatch('notificationclick', event)
    expect(event.notification.close).toHaveBeenCalled()
    expect(shell.focus).toHaveBeenCalled()
    expect(shell.postMessage).toHaveBeenCalledWith({
      type: 'brxsys:navigate',
      url: '/pages/kanban/#task-7',
    })
    expect(frame.postMessage).not.toHaveBeenCalled()
    expect(self.clients.openWindow).not.toHaveBeenCalled()
  })

  it('prefers the focused shell window, and only focuses it without a URL', async () => {
    const first = client('/')
    const focused = client('/settings/pages', { focused: true })
    const { dispatch } = loadWorker({ clients: [first, focused] })
    await dispatch('notificationclick', click(null))
    expect(focused.focus).toHaveBeenCalled()
    expect(focused.postMessage).not.toHaveBeenCalled()
    expect(first.focus).not.toHaveBeenCalled()
  })

  it('opens a new window when no shell is open', async () => {
    const { self, dispatch } = loadWorker({
      clients: [client('/pkg/kanban/'), client('/pkg/agent/', { frameType: 'nested' })],
    })
    await dispatch('notificationclick', click(`${ORIGIN}/pages/agent/#12`))
    expect(self.clients.openWindow).toHaveBeenCalledWith('/pages/agent/#12')
  })

  it('opens other origins as they are, and nothing but http(s)', async () => {
    const shell = client('/')
    const { self, dispatch } = loadWorker({ clients: [shell] })
    await dispatch('notificationclick', click('https://gitlab.example/merge_requests/1'))
    expect(self.clients.openWindow).toHaveBeenCalledWith('https://gitlab.example/merge_requests/1')
    await dispatch('notificationclick', click('javascript:alert(1)'))
    expect(shell.postMessage).toHaveBeenCalledWith({ type: 'brxsys:navigate', url: '/' })
  })
})
