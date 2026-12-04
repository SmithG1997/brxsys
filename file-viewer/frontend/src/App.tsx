import { getModal } from '@brxsys/client'
import { Container, EmptyState } from '@brxsys/ui-kit'
import { Eye } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { fileFromQuery, filesFromData, type ViewerFile } from './files'
import { Loading, Problem } from './States'
import { Viewer } from './Viewer'

/** The viewer's page (`/view`). Paths are relative to wherever the app is served. */
const isView = () => /\/view\/?$/.test(window.location.pathname)

export default function App() {
  if (!isView()) return <Home />
  return getModal() ? <InModal /> : <FullPage />
}

/** Opened by another package in a shell modal, with `{ files, index }` as its data. */
function InModal() {
  const [opened, setOpened] = useState<{ files: ViewerFile[]; index: number } | 'invalid' | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    getModal()
      ?.context()
      .then(
        (context) => setOpened(filesFromData(context.data) ?? 'invalid'),
        (err: unknown) => setError(err instanceof Error ? err.message : String(err)),
      )
  }, [])

  if (error) return <Problem title="Couldn't open the viewer" description={error} />
  if (opened === 'invalid') return <Problem title="Nothing to show" description="The viewer was opened without files." />
  if (!opened) return <Loading />
  return <Viewer files={opened.files} initialIndex={opened.index} inModal />
}

/** One file, from the query: `/pages/file-viewer/view?src=…&name=…&type=…`. */
function FullPage() {
  const [file] = useState(() => fileFromQuery(window.location.search))
  if (!file) return <Problem title="Nothing to show" description="The page's address names no file." />
  return <Viewer files={[file]} initialIndex={0} inModal={false} />
}

function Home() {
  return (
    <Container className="fv-home">
      <EmptyState
        icon={<Eye />}
        title="File viewer"
        description="Other apps open files here: images, video, audio, PDFs and text."
      />
    </Container>
  )
}
