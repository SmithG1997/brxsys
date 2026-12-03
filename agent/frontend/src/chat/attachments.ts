import { useToast } from '@brxsys/ui-kit'
import { useCallback, useEffect, useRef, useState } from 'react'
import type { FileBlock } from '../api'
import { session } from '../session'

/**
 * Files the user attaches to a message: each is uploaded to the system's file store as soon as it's
 * picked (dropped, pasted), shown as a chip with its progress, and sent with the message by its id
 * (see the backend's `attachments.rs`).
 */

/** How many files a message may have, as the backend takes them. */
export const MAX_FILES = 10
/** The largest file the system's file store takes: bigger ones fail at once. */
const MAX_BYTES = 200 * 1024 * 1024

/** The image types the chat shows (and the model sees) as images; the others are chips. */
export const IMAGE_TYPES = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])

/** A file in the composer: on its way to the file store, there, or failed. */
export type Attachment = {
  key: number
  name: string
  size: number
  /** 0 to 1 while it uploads. */
  progress: number
  status: 'uploading' | 'done' | 'failed'
  error?: string
  /** Once it's stored: what the message gets. */
  file?: FileBlock
}

/** What the file store answers for an upload. */
type Uploaded = { id: string; filename: string; content_type: string; size: number }

/** Uploads a file to the system's `POST /api/files` as the user, telling its progress. XHR, as
 * `fetch` can't tell an upload's progress (so unlike `session.fetch`, a refused token isn't
 * tried again with a fresh one). */
async function upload(file: File, onProgress: (done: number) => void, signal: AbortSignal): Promise<FileBlock> {
  if (file.size > MAX_BYTES) throw new Error(`it's over ${MAX_BYTES / 1024 / 1024} MB`)
  const token = await session.token()
  // Removed while the token was on its way.
  if (signal.aborted) throw new DOMException('aborted', 'AbortError')
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest()
    xhr.open('POST', `/api/files?${new URLSearchParams({ filename: file.name || 'file' })}`)
    if (token) xhr.setRequestHeader('Authorization', `Bearer ${token}`)
    // The system takes the type from the header, or guesses it from the name.
    if (file.type) xhr.setRequestHeader('Content-Type', file.type)
    xhr.responseType = 'json'
    xhr.upload.onprogress = (event) => event.lengthComputable && onProgress(event.loaded / event.total)
    xhr.onload = () => {
      const body = xhr.response as (Partial<Uploaded> & { error?: string }) | null
      if (xhr.status >= 200 && xhr.status < 300 && body?.id) {
        resolve({
          type: 'file',
          file_id: body.id,
          filename: body.filename ?? file.name,
          content_type: body.content_type ?? (file.type || 'application/octet-stream'),
          size: body.size ?? file.size,
        })
      } else {
        reject(new Error(body?.error ?? (xhr.status === 413 ? 'the file is too big' : `upload failed (${xhr.status})`)))
      }
    }
    xhr.onerror = () => reject(new Error('the upload broke off'))
    xhr.onabort = () => reject(new DOMException('aborted', 'AbortError'))
    signal.addEventListener('abort', () => xhr.abort(), { once: true })
    xhr.send(file)
  })
}

/** The composer's files: `add` uploads new ones (up to `MAX_FILES` in all), `remove` drops one
 * (stopping its upload), `clear` drops them all once the message took them. */
export function useAttachments() {
  const toast = useToast()
  const [items, setItems] = useState<Attachment[]>([])
  const next = useRef(1)
  const uploads = useRef(new Map<number, AbortController>())
  /** The files in the composer, by key, as soon as they're added or removed (before a render). */
  const keys = useRef(new Set<number>())

  // Uploads still going when the composer goes are stopped: nobody would send them.
  useEffect(() => {
    const running = uploads.current
    return () => {
      for (const controller of running.values()) controller.abort()
    }
  }, [])

  const update = (key: number, change: Partial<Attachment>) =>
    setItems((current) => current.map((item) => (item.key === key ? { ...item, ...change } : item)))

  const add = useCallback(
    (files: Iterable<File>) => {
      const list = [...files]
      if (list.length === 0) return
      const room = MAX_FILES - keys.current.size
      if (list.length > room) {
        toast({ tone: 'rose', message: `A message can have at most ${MAX_FILES} files.` })
      }
      const taken = list.slice(0, Math.max(room, 0))
      const added: Attachment[] = taken.map((file) => ({
        key: next.current++,
        name: file.name || 'file',
        size: file.size,
        progress: 0,
        status: 'uploading',
      }))
      for (const item of added) keys.current.add(item.key)
      setItems((current) => [...current, ...added])
      added.forEach((item, index) => {
        const controller = new AbortController()
        uploads.current.set(item.key, controller)
        upload(taken[index], (progress) => update(item.key, { progress }), controller.signal).then(
          (file) => update(item.key, { status: 'done', progress: 1, file }),
          (err: unknown) => {
            if (controller.signal.aborted) return
            update(item.key, { status: 'failed', error: err instanceof Error ? err.message : String(err) })
          },
        ).finally(() => uploads.current.delete(item.key))
      })
    },
    [toast],
  )

  const remove = useCallback((key: number) => {
    uploads.current.get(key)?.abort()
    uploads.current.delete(key)
    keys.current.delete(key)
    setItems((current) => current.filter((item) => item.key !== key))
  }, [])

  const clear = useCallback(() => {
    for (const controller of uploads.current.values()) controller.abort()
    uploads.current.clear()
    keys.current.clear()
    setItems([])
  }, [])

  return { items, add, remove, clear }
}

/** A size in bytes, for people. */
export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}
