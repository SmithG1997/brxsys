import { useEffect } from 'react'
import { navigate } from '../router'

/** Replaces the current history entry, so going back skips the redirecting route. */
export function Redirect({ to }: { to: string }) {
  useEffect(() => navigate(to, { replace: true }), [to])
  return null
}
