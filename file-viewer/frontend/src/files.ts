/** A file to show, as openers pass it: where it is on the system's origin, and what it is. */
export type ViewerFile = {
  /** `/api/files/<id>` or `/pkg/<package>/<path>`. */
  src: string
  name: string
  contentType?: string
  size?: number
}

export type Kind = 'image' | 'video' | 'audio' | 'pdf' | 'text' | 'other'

/** Larger text files are offered as a download instead. */
export const TEXT_MAX_BYTES = 2 * 1024 * 1024
const SRC_MAX_LEN = 2048

/**
 * Why `src` can't be shown, or null when it can: only the system file store (`/api/files/<id>`)
 * and a package's own URLs (`/pkg/<package>/<path>`) are allowed. The backend has the same rules
 * in `backend/src/source.rs`; keep them alike.
 */
export function refuseSrc(src: string): string | null {
  if (!src || src.length > SRC_MAX_LEN) return 'The address is empty or too long.'
  // Printable ASCII only, and nothing a URL parser reads as another host or a fragment.
  if (!/^[\x21-\x7e]+$/.test(src) || /[\\#]/.test(src)) return 'The address has characters a path mustn’t have.'
  if (src.startsWith('/api/files/')) {
    return /^[A-Za-z0-9]{1,64}$/.test(src.slice('/api/files/'.length)) ? null : 'Not a file of the file store.'
  }
  const match = /^\/pkg\/([^/]*)\/(.*)$/.exec(src)
  if (!match) return 'Only files of this system can be shown.'
  const [, pkg, rest] = match
  if (!/^[a-z0-9_-]{1,64}$/.test(pkg)) return 'Not a package name.'
  const path = rest.split('?')[0]
  if (!path) return 'The address names no file.'
  if (/%(2e|2f|5c|00)/i.test(path)) return 'The address has encoded dots or slashes.'
  if (path.split('/').some((segment) => segment === '' || segment === '.' || segment === '..')) {
    return 'The address has empty or dot segments.'
  }
  return null
}

/** `value` as a file, if it looks like one; its `src` is checked separately. */
export function asFile(value: unknown): ViewerFile | null {
  if (typeof value !== 'object' || value === null) return null
  const { src, name, contentType, size } = value as Record<string, unknown>
  if (typeof src !== 'string') return null
  const file: ViewerFile = { src, name: typeof name === 'string' && name.trim() ? name : nameFromSrc(src) }
  if (typeof contentType === 'string' && contentType.trim()) file.contentType = contentType.trim()
  // Only for showing until the view knows better: openers (and links) can say anything.
  if (typeof size === 'number' && Number.isSafeInteger(size) && size >= 0) file.size = size
  return file
}

/** The files and the one to show first, from what a modal was opened with (`{ files, index }`). */
export function filesFromData(data: unknown): { files: ViewerFile[]; index: number } | null {
  if (typeof data !== 'object' || data === null) return null
  const { files, index } = data as { files?: unknown; index?: unknown }
  if (!Array.isArray(files)) return null
  const parsed = files.map(asFile).filter((file): file is ViewerFile => file !== null)
  if (parsed.length === 0) return null
  const start = typeof index === 'number' && Number.isInteger(index) ? index : 0
  return { files: parsed, index: Math.min(Math.max(start, 0), parsed.length - 1) }
}

/** The single file of a full page, from its query: `src`, `name`, `type` and `size`. */
export function fileFromQuery(search: string): ViewerFile | null {
  const params = new URLSearchParams(search)
  const size = params.get('size')
  return asFile({
    src: params.get('src'),
    name: params.get('name'),
    contentType: params.get('type'),
    size: size !== null && size !== '' ? Number(size) : undefined,
  })
}

/** The last part of the path, for a file without a name. */
export function nameFromSrc(src: string): string {
  const path = src.split('?')[0]
  const last = path.slice(path.lastIndexOf('/') + 1)
  try {
    return decodeURIComponent(last) || 'file'
  } catch {
    return last || 'file'
  }
}

/** Images every current browser draws. */
const IMAGE_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
  'image/avif',
  'image/svg+xml',
  'image/bmp',
  'image/x-icon',
  'image/vnd.microsoft.icon',
])
const TEXT_TYPES = new Set([
  'application/json',
  'application/xml',
  'application/yaml',
  'application/x-yaml',
  'application/toml',
  'application/javascript',
  'application/x-javascript',
  'application/ecmascript',
  'application/typescript',
  'application/x-sh',
  'application/x-shellscript',
  'application/sql',
  'application/graphql',
  'application/x-ndjson',
  'application/ndjson',
])

const EXTENSIONS: Record<Kind, string[]> = {
  image: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'avif', 'svg', 'bmp', 'ico'],
  video: ['mp4', 'm4v', 'webm', 'mov', 'ogv'],
  audio: ['mp3', 'm4a', 'aac', 'wav', 'ogg', 'oga', 'opus', 'flac', 'weba'],
  pdf: ['pdf'],
  text: [
    'txt', 'text', 'md', 'markdown', 'rst', 'adoc', 'log', 'csv', 'tsv',
    'json', 'jsonl', 'ndjson', 'json5', 'xml', 'yaml', 'yml', 'toml', 'ini', 'cfg', 'conf', 'env', 'properties',
    'js', 'mjs', 'cjs', 'jsx', 'ts', 'mts', 'cts', 'tsx', 'css', 'scss', 'sass', 'less', 'html', 'htm', 'vue', 'svelte',
    'rs', 'py', 'rb', 'go', 'java', 'kt', 'kts', 'scala', 'swift', 'c', 'h', 'cc', 'cpp', 'hpp', 'cs', 'php', 'pl',
    'lua', 'r', 'dart', 'ex', 'exs', 'erl', 'hs', 'clj', 'sql', 'graphql', 'gql', 'proto', 'sh', 'bash', 'zsh', 'fish',
    'ps1', 'bat', 'dockerfile', 'makefile', 'cmake', 'gradle', 'tf', 'hcl', 'nix', 'lock', 'diff', 'patch', 'tex',
    'gitignore', 'dockerignore', 'editorconfig',
  ],
  other: [],
}

/** The content type without parameters, lowercase. */
function essence(contentType: string | undefined): string {
  return (contentType ?? '').split(';')[0].trim().toLowerCase()
}

function kindOfType(type: string): Kind | null {
  if (!type || type === 'application/octet-stream' || type === 'binary/octet-stream') return null
  if (type.startsWith('image/')) return IMAGE_TYPES.has(type) ? 'image' : 'other'
  if (type.startsWith('video/')) return 'video'
  if (type.startsWith('audio/')) return 'audio'
  if (type === 'application/pdf') return 'pdf'
  if (type.startsWith('text/') || TEXT_TYPES.has(type) || type.endsWith('+json') || type.endsWith('+xml')) {
    return 'text'
  }
  return 'other'
}

function kindOfName(name: string): Kind {
  const lower = name.toLowerCase()
  const dot = lower.lastIndexOf('.')
  // `Dockerfile`, `.gitignore`: the whole name.
  const extension = dot >= 0 ? lower.slice(dot + 1) : lower
  for (const kind of ['image', 'video', 'audio', 'pdf', 'text'] as const) {
    if (EXTENSIONS[kind].includes(extension)) return kind
  }
  return 'other'
}

/**
 * How a file is shown: by its content type, else (none, or `application/octet-stream`) by the
 * extension of its name. Not by the size the opener passed, which a link can forge: the text view
 * itself offers a download for text over `TEXT_MAX_BYTES`, by what the system sends.
 */
export function kindOf(file: ViewerFile): Kind {
  return kindOfType(essence(file.contentType)) ?? kindOfName(file.name)
}

/** This package's name, from where its page is served (`/pkg/<name>/…`). */
export function packageName(pathname = window.location.pathname): string {
  return /^\/pkg\/([^/]+)\//.exec(pathname)?.[1] ?? 'file-viewer'
}

/** The shell's full page for one file, e.g. for "Open in new tab". */
export function fullPageUrl(file: ViewerFile, pkg = packageName()): string {
  const params = new URLSearchParams({ src: file.src, name: file.name })
  if (file.contentType) params.set('type', file.contentType)
  if (file.size !== undefined) params.set('size', String(file.size))
  return `/pages/${pkg}/view?${params}`
}
