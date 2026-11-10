import { createFrameHost, type Grant } from '@brxsys/client'
import { useEffect, useRef } from 'react'
import { useAuth } from '../auth/AuthContext'

/** A package's page in an iframe, answering its token requests with tokens for the signed-in user
 * in that package. */
export function PackageFrame({
  pkg,
  url,
  title,
  className,
}: {
  pkg: string
  url: string
  title: string
  className?: string
}) {
  const { authFetch } = useAuth()
  const iframe = useRef<HTMLIFrameElement>(null)

  useEffect(() => {
    const host = createFrameHost({
      mint: (name) =>
        authFetch<Grant>('/api/auth/package-token', { method: 'POST', body: { package: name } }),
    })
    host.register(iframe.current!, pkg)
    return () => host.dispose()
  }, [authFetch, pkg])

  return <iframe ref={iframe} className={className} src={url} title={title} />
}
