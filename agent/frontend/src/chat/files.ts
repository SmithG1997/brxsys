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

/** A fetched file: its blob URL. */
export type FileBlob = { url: string }

/** Kept for the page's life, so re-renders (a streaming reply) and session switches don't fetch
 * again. The blob URLs are never revoked: a cached one may be shown again at any time. */
const blobs = new Map<string, Promise<FileBlob>>()
/** The files fetched already, for showing them on the first render without a loading frame. */
const loaded = new Map<string, FileBlob>()

/** The file's bytes as a blob URL, fetched with the user's token. A failed fetch isn't kept, so a
 * later one tries again. Only for images: other files (a video may be 200 MB) open in the file
 * viewer, which streams them. */
export function fileBlob(id: string): Promise<FileBlob> {
  let file = blobs.get(id)
  if (!file) {
    file = session.fetch(`/api/files/${id}`).then(async (response) => {
      if (!response.ok) throw new Error(`couldn't load the file (${response.status})`)
      const fetched = { url: URL.createObjectURL(await response.blob()) }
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

/** What the file store's `/api/files/<id>/meta` says of a file. */
export type FileMeta = { filename: string; content_type: string; size: number }

/** Kept like the blobs (a file's meta doesn't change); a failed or refused read isn't kept. */
const metas = new Map<string, Promise<FileMeta | null>>()
const knownMetas = new Map<string, FileMeta>()
/** The files the store said aren't there (404), so the viewer doesn't go through them. Not kept
 * for other failures (e.g. the network), which a later read may get past. */
const gone = new Set<string>()

/** The file's meta from the store, or `null` when it can't be read (e.g. it's gone). */
export function fileMeta(id: string): Promise<FileMeta | null> {
  let meta = metas.get(id)
  if (!meta) {
    meta = session
      .fetch(`/api/files/${id}/meta`)
      .then(async (response) => {
        if (response.status === 404) gone.add(id)
        if (!response.ok) throw new Error(`HTTP ${response.status}`)
        const body = (await response.json()) as Partial<FileMeta> | null
        if (typeof body?.filename !== 'string' || typeof body.content_type !== 'string') {
          throw new Error('not a file')
        }
        const found = { filename: body.filename, content_type: body.content_type, size: Number(body.size) || 0 }
        knownMetas.set(id, found)
        return found
      })
      .catch(() => {
        metas.delete(id)
        return null
      })
    metas.set(id, meta)
  }
  return meta
}

/** The file's meta if it's been read already, else `null`. */
export function knownMeta(id: string): FileMeta | null {
  return knownMetas.get(id) ?? null
}

/** Whether the store said the file isn't there (its meta read got a 404). */
export function fileGone(id: string): boolean {
  return gone.has(id)
}

/** Whether a content type is an image's (the parameters and case aside). */
export function isImageType(contentType: string): boolean {
  return contentType.split(';')[0].trim().toLowerCase().startsWith('image/')
}

/** The parts of a Markdown syntax tree (mdast) that links and images are found in. */
export type MarkdownNode = { type: string; url?: string; identifier?: string; children?: MarkdownNode[] }

/**
 * The file store ids of the files a parsed Markdown text links or shows, in order, each once:
 * links (autolinks too), images, and references to definitions. Read from the syntax tree, so URLs
 * that are only text in code spans and code blocks aren't taken, nor definitions nothing uses.
 */
export function linkedFileIds(tree: MarkdownNode): string[] {
  const definitions = new Map<string, string>()
  const collectDefinitions = (node: MarkdownNode) => {
    if (node.type === 'definition' && node.identifier && node.url !== undefined) {
      // The first definition of a label wins, as in CommonMark.
      if (!definitions.has(node.identifier)) definitions.set(node.identifier, node.url)
    }
    node.children?.forEach(collectDefinitions)
  }
  collectDefinitions(tree)
  const ids: string[] = []
  const walk = (node: MarkdownNode) => {
    let url: string | undefined
    if (node.type === 'link' || node.type === 'image') url = node.url
    else if (node.type === 'linkReference' || node.type === 'imageReference') {
      url = node.identifier ? definitions.get(node.identifier) : undefined
    }
    const id = fileId(url)
    if (id !== null && !ids.includes(id)) ids.push(id)
    node.children?.forEach(walk)
  }
  walk(tree)
  return ids
}
