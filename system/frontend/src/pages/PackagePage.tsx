import { createFrameHost, type Grant } from '@brxsys/client'
import { Container } from '@brxsys/ui-kit'
import { useEffect, useRef } from 'react'
import { useAuth } from '../auth/AuthContext'
import { usePages, type Page } from '../package-pages/PagesContext'
import { NotFoundPage } from './NotFoundPage'

/** A package's page, in an iframe filling everything below the top bar. */
export function PackagePage({ id }: { id: number }) {
  const { pages } = usePages()

  if (pages === null) {
    return (
      <div className="app-center">
        <span className="bx-spinner" aria-label="Loading" />
      </div>
    )
  }
  const page = pages.find((page) => page.id === id)
  if (!page) {
    return (
      <Container className="page">
        <NotFoundPage />
      </Container>
    )
  }
  return <PackageFrame key={page.id} page={page} />
}

/** The iframe, answering its token requests with tokens for the signed-in user in its package. */
function PackageFrame({ page }: { page: Page }) {
  const { authFetch } = useAuth()
  const iframe = useRef<HTMLIFrameElement>(null)

  useEffect(() => {
    const host = createFrameHost({
      mint: (pkg) =>
        authFetch<Grant>('/api/auth/package-token', { method: 'POST', body: { package: pkg } }),
    })
    host.register(iframe.current!, page.package)
    return () => host.dispose()
  }, [authFetch, page.package])

  return <iframe ref={iframe} className="package-frame" src={page.url} title={page.title} />
}
