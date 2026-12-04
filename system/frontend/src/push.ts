import { useEffect } from 'react'
import { navigate } from './router'

// The shell's side of the service worker (public/sw.js) and Web Push.

const SW_URL = '/sw.js'

/** Whether this browser can get push notifications (iOS only in an app added to the Home Screen). */
export function pushSupported(): boolean {
  return (
    window.isSecureContext &&
    'serviceWorker' in navigator &&
    'PushManager' in window &&
    'Notification' in window
  )
}

/**
 * Registers the service worker, and follows the URLs of the notifications tapped while brxsys is
 * open. Called once, on start.
 */
export function registerServiceWorker() {
  if (!('serviceWorker' in navigator)) return
  navigator.serviceWorker
    .register(SW_URL, { scope: '/' })
    .catch((err: unknown) => console.warn('brxsys: the service worker failed to register', err))
  navigator.serviceWorker.addEventListener('message', (event: MessageEvent) => {
    const url = navigateMessageUrl(event.data)
    if (url) navigate(url)
  })
  navigator.serviceWorker.startMessages()
}

/** The in-app path of a `brxsys:navigate` message from the service worker, else null. */
export function navigateMessageUrl(data: unknown): string | null {
  if (typeof data !== 'object' || data === null) return null
  const { type, url } = data as { type?: unknown; url?: unknown }
  if (type !== 'brxsys:navigate' || typeof url !== 'string') return null
  // A path on this origin only: not `//host/...` nor a full URL.
  if (!url.startsWith('/') || url.startsWith('//') || url.startsWith('/\\')) return null
  return url
}

/** Whether `data` is the service worker's `brxsys:notification`: a push arrived. */
export function isNotificationMessage(data: unknown): boolean {
  return (
    typeof data === 'object' &&
    data !== null &&
    (data as { type?: unknown }).type === 'brxsys:notification'
  )
}

/** Calls `onPush` whenever the service worker says a push arrived. Returns what stops it. */
export function onPushArrived(onPush: () => void): () => void {
  if (!('serviceWorker' in navigator)) return () => {}
  const listener = (event: MessageEvent) => {
    if (isNotificationMessage(event.data)) onPush()
  }
  navigator.serviceWorker.addEventListener('message', listener)
  return () => navigator.serviceWorker.removeEventListener('message', listener)
}

/**
 * Hands the signed-in user's token (null when signed out) to the service worker, which needs it to
 * register a subscription the browser renewed while no page was open.
 */
export function useServiceWorkerToken(token: string | null, known: boolean) {
  useEffect(() => {
    if (!known || !('serviceWorker' in navigator)) return
    let cancelled = false
    const send = () => {
      void navigator.serviceWorker.ready.then((registration) => {
        if (!cancelled) registration.active?.postMessage({ type: 'brxsys:token', token })
      })
    }
    send()
    // A new version of the worker starts without it.
    navigator.serviceWorker.addEventListener('controllerchange', send)
    return () => {
      cancelled = true
      navigator.serviceWorker.removeEventListener('controllerchange', send)
    }
  }, [token, known])
}

/** The service worker's registration, registering it if the start-up registration failed. */
export async function serviceWorkerRegistration(): Promise<ServiceWorkerRegistration> {
  const registration = await navigator.serviceWorker.getRegistration('/')
  if (!registration) await navigator.serviceWorker.register(SW_URL, { scope: '/' })
  return navigator.serviceWorker.ready
}

/** This browser's push subscription, if it has one. */
export async function currentSubscription(): Promise<PushSubscription | null> {
  if (!pushSupported()) return null
  const registration = await navigator.serviceWorker.getRegistration('/')
  return (await registration?.pushManager.getSubscription()) ?? null
}

/** A base64url string (the VAPID public key) as bytes, for `applicationServerKey`. */
export function base64UrlToBytes(value: string): Uint8Array<ArrayBuffer> {
  const base64 = value.replace(/-/g, '+').replace(/_/g, '/')
  const binary = atob(base64 + '='.repeat((4 - (base64.length % 4)) % 4))
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i)
  return bytes
}

/** Whether a subscription's `applicationServerKey` is `key`. */
export function sameKey(subscriptionKey: ArrayBuffer | null | undefined, key: Uint8Array): boolean {
  if (!subscriptionKey) return false
  const bytes = new Uint8Array(subscriptionKey)
  return bytes.length === key.length && bytes.every((byte, i) => byte === key[i])
}

/**
 * Subscribes this browser with the system's VAPID key. An earlier subscription made with another
 * key (e.g. another system's on this origin) is replaced: pushes signed with ours wouldn't reach it.
 */
export async function subscribe(publicKey: string): Promise<PushSubscription> {
  const registration = await serviceWorkerRegistration()
  const key = base64UrlToBytes(publicKey)
  const existing = await registration.pushManager.getSubscription()
  if (existing) {
    if (sameKey(existing.options.applicationServerKey, key)) return existing
    await existing.unsubscribe()
  }
  return registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key })
}
