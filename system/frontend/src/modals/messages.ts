import {
  MODAL_CLOSE,
  MODAL_CONTEXT,
  MODAL_DATA_MAX_BYTES,
  MODAL_OPEN,
  MODAL_RESIZE,
  MODAL_SIZES,
  MODAL_TITLE,
  type ModalSize,
} from '@brxsys/client'

// The shell's checks of the modal messages that frames post to it (see `@brxsys/client`'s
// protocol). Everything here comes from a package page, so nothing is trusted: anything off is
// refused with an error for the frame.

/** How long a modal's title may be; longer ones are cut. */
export const MAX_TITLE_LENGTH = 200

export type ModalMessage =
  | { kind: 'open'; id: string; pkg: string; url: string; size: ModalSize; data: unknown }
  | { kind: 'context'; id: string }
  | { kind: 'close'; result: unknown }
  | { kind: 'resize'; height: number }
  | { kind: 'title'; title: string }

export type Checked =
  | { ok: true; message: ModalMessage }
  /** `id` is the request's, when it had a usable one, for the error answer. */
  | { ok: false; id: string | null; error: string }

/** Where a package's URL points: `/pkg/<package>/…` on `origin`, as the package and the URL. */
export function checkModalUrl(url: unknown, origin: string): { pkg: string; url: string } | { error: string } {
  if (typeof url !== 'string' || url === '') return { error: 'the url must be a string' }
  let parsed: URL
  try {
    parsed = new URL(url, origin)
  } catch {
    return { error: `not a URL: ${url}` }
  }
  // The parser has resolved `..` and `%2e%2e` by now, so `/pkg/x/../../api` is `/api` here.
  const match = /^\/pkg\/([A-Za-z0-9_.-]+)(\/.*)?$/.exec(parsed.pathname)
  if (parsed.origin !== origin || !match || match[1] === '.' || match[1] === '..') {
    return { error: 'the url must be a package page on this system: /pkg/<package>/<path>' }
  }
  const [, pkg, path] = match
  return { pkg, url: `/pkg/${pkg}${path ?? '/'}${parsed.search}${parsed.hash}` }
}

/** `value` as JSON, at most `MODAL_DATA_MAX_BYTES` serialized: a plain copy of it, or an error. */
export function checkJson(value: unknown, what: string): { value: unknown } | { error: string } {
  if (value === undefined) return { value: undefined }
  let json: string | undefined
  try {
    json = JSON.stringify(value)
  } catch {
    return { error: `the ${what} must be JSON` }
  }
  if (json === undefined) return { error: `the ${what} must be JSON` }
  if (new TextEncoder().encode(json).length > MODAL_DATA_MAX_BYTES) {
    return { error: `the ${what} is over ${MODAL_DATA_MAX_BYTES / 1024 / 1024} MB as JSON` }
  }
  // A copy as JSON gives it: no Maps, Dates or other things the page couldn't send as JSON.
  return { value: JSON.parse(json) as unknown }
}

/**
 * Checks a modal message (`isModalMessage` from `@brxsys/client`) posted to the shell from a page on
 * `origin`. Which frame may send which kind (`open` from the shell's frames, the rest from modal
 * frames only) is the caller's to check.
 */
export function checkModalMessage(message: { type: string; [key: string]: unknown }, origin: string): Checked {
  const id = typeof message.id === 'string' && message.id !== '' ? message.id : null
  const refuse = (error: string): Checked => ({ ok: false, id, error })
  switch (message.type) {
    case MODAL_OPEN: {
      if (id === null) return refuse('the request needs an id')
      const size = message.size ?? 'medium'
      if (typeof size !== 'string' || !(MODAL_SIZES as readonly string[]).includes(size)) {
        return refuse(`the size must be one of ${MODAL_SIZES.join(', ')}`)
      }
      const target = checkModalUrl(message.url, origin)
      if ('error' in target) return refuse(target.error)
      const data = checkJson(message.data, 'data')
      if ('error' in data) return refuse(data.error)
      return {
        ok: true,
        message: { kind: 'open', id, pkg: target.pkg, url: target.url, size: size as ModalSize, data: data.value },
      }
    }
    case MODAL_CONTEXT:
      if (id === null) return refuse('the request needs an id')
      return { ok: true, message: { kind: 'context', id } }
    case MODAL_CLOSE: {
      const result = checkJson(message.result, 'result')
      if ('error' in result) return refuse(result.error)
      return { ok: true, message: { kind: 'close', result: result.value } }
    }
    case MODAL_RESIZE: {
      const { height } = message
      if (typeof height !== 'number' || !Number.isFinite(height) || height < 0) {
        return refuse('the height must be a number of pixels')
      }
      return { ok: true, message: { kind: 'resize', height: Math.ceil(height) } }
    }
    case MODAL_TITLE: {
      const { title } = message
      if (typeof title !== 'string') return refuse('the title must be a string')
      return { ok: true, message: { kind: 'title', title: title.slice(0, MAX_TITLE_LENGTH) } }
    }
    default:
      return refuse(`unknown message type ${message.type}`)
  }
}
