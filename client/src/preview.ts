import { packageUrl } from './protocol'
import type { Session } from './session'

/** A file to preview: where it is on the system's origin, and what it is. */
export type PreviewFile = {
  /** `/api/files/<id>` (the system file store) or `/pkg/<package>/<path>` (a package's own file URL). */
  src: string
  name: string
  contentType?: string
  size?: number
}

/** The label a file viewer package carries in its manifest (`"brxsys.file-viewer": "1"`). */
export const FILE_VIEWER_LABEL = 'brxsys.file-viewer'

type PackageView = { name: string; status?: string; labels?: Record<string, string> }

const viewers = new WeakMap<Session, Promise<string | null>>()

/**
 * The name of the installed file viewer (the package labelled `brxsys.file-viewer`), or null when
 * there's none. Asked through the system's package list, which a package page's token may read;
 * remembered per session once found.
 */
export function findFileViewer(session: Session): Promise<string | null> {
  let found = viewers.get(session)
  if (!found) {
    found = (async () => {
      const response = await session.fetch(`/api/packages?label=${encodeURIComponent(`${FILE_VIEWER_LABEL}=1`)}`)
      if (!response.ok) throw new Error(`HTTP ${response.status}`)
      const packages = (await response.json()) as PackageView[]
      const viewer = packages.find((pkg) => pkg.status === 'running') ?? packages[0]
      return viewer?.name ?? null
    })()
    // Not found (or the list couldn't be read): asked again next time, it may be installed by then.
    const asked = found
    found.then(
      (name) => name === null && viewers.get(session) === asked && viewers.delete(session),
      () => viewers.get(session) === asked && viewers.delete(session),
    )
    viewers.set(session, found)
  }
  return found
}

/** The viewer's full page for one file, in the shell: `/pages/<viewer>/view?src=…&name=…&type=…`. */
export function fileViewerPage(viewer: string, file: PreviewFile): string {
  const params = new URLSearchParams({ src: file.src, name: file.name })
  if (file.contentType) params.set('type', file.contentType)
  if (file.size !== undefined) params.set('size', String(file.size))
  return `/pages/${viewer}/view?${params}`
}

/**
 * Shows `files` in the file viewer, starting at `index`: in a full-size shell modal, resolving
 * when it's closed. Without a shell (the page isn't embedded) it opens the viewer's full page for
 * that file in a new tab instead; without a viewer installed, it downloads the file. Call it from
 * a click: browsers allow new tabs only then.
 */
export async function previewFiles(session: Session, files: PreviewFile[], index = 0): Promise<void> {
  const file = files[index]
  if (!file) throw new RangeError('no file at that index')
  const viewer = await findFileViewer(session).catch(() => null)
  if (viewer) {
    const inShell = window.parent !== window
    if (inShell) {
      try {
        await session.openModal(packageUrl(viewer, '/view'), { size: 'full', data: { files, index } })
        return
      } catch {
        // Refused (e.g. an old shell without modals): the full page instead.
      }
    }
    window.open(fileViewerPage(viewer, file), '_blank', 'noopener')
    return
  }
  await downloadFile(session, file)
}

/** Downloads the file with the session's token, under its name. */
async function downloadFile(session: Session, file: PreviewFile): Promise<void> {
  const response = await session.fetch(file.src)
  if (!response.ok) {
    // Perhaps it needs no token, or the browser has a better answer to show.
    window.open(file.src, '_blank', 'noopener')
    return
  }
  const url = URL.createObjectURL(await response.blob())
  const link = document.createElement('a')
  link.href = url
  link.download = file.name
  document.body.append(link)
  link.click()
  link.remove()
  // After the browser has taken the download.
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
}
