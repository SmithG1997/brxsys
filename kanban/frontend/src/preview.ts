import { previewFiles, type PreviewFile } from '@brxsys/client'
import { createContext } from 'react'
import { attachmentUrl, type Attachment } from './api'
import { session } from './session'

/** The files of the task a Markdown text is on, for its attachments to open with them. */
export const TaskFiles = createContext<Attachment[]>([])

/**
 * An attachment's URL on the system's origin, `/pkg/<this package>/api/attachments/<id>`, as the
 * file viewer takes it. The package's name is where this page is served from.
 */
export function attachmentSrc(id: number, pathname = window.location.pathname): string {
  const pkg = /^\/pkg\/([^/]+)\//.exec(pathname)?.[1]
  if (pkg) return `/pkg/${pkg}/${attachmentUrl(id)}`
  return new URL(attachmentUrl(id), document.baseURI).pathname
}

export function previewFile(file: Attachment): PreviewFile {
  return { src: attachmentSrc(file.id), name: file.filename, contentType: file.content_type, size: file.size }
}

/** The preview being opened or shown, so a double click doesn't stack a second viewer on it. */
let opening: Promise<void> | null = null

/**
 * Opens the attachment `id` in the file viewer (a shell modal), with `files` to go through with
 * ←/→. One that isn't among them (e.g. another task's) opens alone, under `name`. The viewer
 * streams the file: nothing is fetched here. Call it from a click. While a preview is opening or
 * open, another call does nothing and gets that one's promise.
 */
export function openAttachment(files: Attachment[], id: number, name?: string): Promise<void> {
  if (opening) return opening
  const index = files.findIndex((file) => file.id === id)
  const shown =
    index >= 0
      ? previewFiles(session, files.map(previewFile), index)
      : previewFiles(session, [{ src: attachmentSrc(id), name: name?.trim() || `file ${id}` }])
  const current = shown.finally(() => {
    if (opening === current) opening = null
  })
  opening = current
  return current
}
