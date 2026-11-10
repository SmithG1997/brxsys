import { Container } from '@brxsys/ui-kit'
import { PackageFrame } from '../components/PackageFrame'
import { usePages } from '../package-pages/PagesContext'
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
  return (
    <PackageFrame
      key={page.id}
      className="package-frame"
      pkg={page.package}
      url={page.url}
      title={page.title}
    />
  )
}
