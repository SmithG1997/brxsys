// The token handshake between a package page and the frame that embeds it. Both sides are on the
// system's origin. The page only asks; the embedding frame decides which package the page is and
// answers with a token for it, so a page can't ask for another package's token.

/**
 * Posted by a page to `window.parent`, with a `MessagePort` transferred along (`event.ports[0]`)
 * for the answer.
 */
export const TOKEN_REQUEST = 'brxsys:token-request'
/**
 * The parent's answer, posted on the request's port. Pages from before the port came without one:
 * those get it posted back to the requesting frame's window.
 */
export const TOKEN_RESPONSE = 'brxsys:token'

export type TokenRequest = { type: typeof TOKEN_REQUEST; id: string }

/** A token for a user inside a package, as the system's `POST /api/auth/package-token` returns it. */
export type Grant = {
  token: string
  /** Seconds until it expires. */
  expires_in: number
  package: string
  user: { id: number; username: string }
}

export type TokenResponse = { type: typeof TOKEN_RESPONSE; id: string } & (
  | { grant: Grant; error?: undefined }
  | { grant?: undefined; error: string }
)

export function isTokenRequest(data: unknown): data is TokenRequest {
  return (
    typeof data === 'object' &&
    data !== null &&
    (data as TokenRequest).type === TOKEN_REQUEST &&
    typeof (data as TokenRequest).id === 'string'
  )
}

export function isTokenResponse(data: unknown): data is TokenResponse {
  return (
    typeof data === 'object' &&
    data !== null &&
    (data as TokenResponse).type === TOKEN_RESPONSE &&
    typeof (data as TokenResponse).id === 'string'
  )
}

/** Where the system serves a package's path, e.g. `/pkg/demo_app/`. */
export function packageUrl(pkg: string, path = '/'): string {
  return `/pkg/${pkg}${path.startsWith('/') ? path : `/${path}`}`
}
