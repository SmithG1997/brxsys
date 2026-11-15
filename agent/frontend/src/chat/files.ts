import { session } from '../session'

/**
 * Files in the system's file store (`/api/files/<id>`). They need the user's token, which an
 * <img> or a plain link can't send, so they're fetched with it and shown from blob URLs.
 */

const FILE_PATH = /^\/api\/files\/([A-Za-z0-9_-]+)$/

/**
 * The file store id in a Markdown URL: `/api/files/<id>`, or the same on this page's origin
 * (`https://<host>/api/files/<id>`). Anything else (other paths, hosts, `/meta`) is `null`.
 */
export function fileId(url: string | undefined | null): string | null {
  if (!url) return null
  let parsed: URL
  try {
    // Only root-relative ("/api/…", not "//host/…") or absolute URLs: a relative "api/files/…"
    // would be under the package's own path.
    if (url.startsWith('/') && !url.startsWith('//')) parsed = new URL(url, window.location.origin)
    else {
      parsed = new URL(url)
      if (parsed.origin !== window.location.origin) return null
    }
  } catch {
    return null
  }
  return FILE_PATH.exec(parsed.pathname)?.[1] ?? null
}

/** A fetched file: its blob URL, and its name if the response's `Content-Disposition` gave one. */
export type FileBlob = { url: string; filename: string | null }

/** Kept for the page's life, so re-renders (a streaming reply) and session switches don't fetch
 * again. The blob URLs are never revoked: a cached one may be shown again at any time. */
const blobs = new Map<string, Promise<FileBlob>>()
/** The files fetched already, for showing them on the first render without a loading frame. */
const loaded = new Map<string, FileBlob>()

/** The file's bytes as a blob URL, fetched with the user's token. A failed fetch isn't kept, so a
 * later one tries again. */
export function fileBlob(id: string): Promise<FileBlob> {
  let file = blobs.get(id)
  if (!file) {
    file = session.fetch(`/api/files/${id}`).then(async (response) => {
      if (!response.ok) throw new Error(`couldn't load the file (${response.status})`)
      const filename = dispositionFilename(response.headers.get('Content-Disposition'))
      const fetched = { url: URL.createObjectURL(await response.blob()), filename }
      loaded.set(id, fetched)
      return fetched
    })
    file.catch(() => blobs.delete(id))
    blobs.set(id, file)
  }
  return file
}

/** The files whose bytes didn't decode as an image (e.g. a PDF in `![…](…)`), so a revisit shows
 * them as unavailable at once instead of painting broken images first. */
const notImages = new Set<string>()

export function markUndecodable(id: string): void {
  notImages.add(id)
}

export function undecodable(id: string): boolean {
  return notImages.has(id)
}

/** The file if it's been fetched already, else `null`. */
export function loadedFile(id: string): FileBlob | null {
  return loaded.get(id) ?? null
}

/** The file name in a `Content-Disposition` header: `filename*` (RFC 5987) first, then `filename`. */
export function dispositionFilename(header: string | null): string | null {
  if (!header) return null
  const extended = /filename\*\s*=\s*([^']*)'[^']*'([^;]*)/i.exec(header)
  if (extended) {
    try {
      const name = decodeURIComponent(extended[2].trim())
      if (name) return name
    } catch {
      // A malformed encoding: fall back to the plain name.
    }
  }
  const plain = /(?:^|;)\s*filename\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^;]*))/i.exec(header)
  const name = plain ? (plain[1]?.replace(/\\(.)/g, '$1') ?? plain[2]?.trim()) : null
  return name || null
}

/** The names `/meta` gave, kept like the blobs (a file's name doesn't change). */
const metaNames = new Map<string, string>()

/** The file's name from `/meta`, for files the download answers inline (images, text). */
async function metaFilename(id: string): Promise<string | null> {
  const known = metaNames.get(id)
  if (known) return known
  try {
    const response = await session.fetch(`/api/files/${id}/meta`)
    if (!response.ok) return null
    const meta: unknown = await response.json()
    const name = (meta as { filename?: unknown } | null)?.filename
    if (typeof name !== 'string' || !name) return null
    metaNames.set(id, name)
    return name
  } catch {
    return null
  }
}

/**
 * Downloads the file under its name: from the download's `Content-Disposition`, else `/meta`, else
 * `fallback` (e.g. the link's text), else the id.
 */
export async function downloadFile(id: string, fallback: string): Promise<void> {
  const file = await fileBlob(id)
  const name = file.filename ?? (await metaFilename(id)) ?? (fallback.trim() || id)
  const link = document.createElement('a')
  link.href = file.url
  link.download = name
  link.rel = 'noopener'
  document.body.append(link)
  link.click()
  link.remove()
}
