import { previewFiles, type PreviewFile } from '@brxsys/client'
import { useToast } from '@brxsys/ui-kit'
import { useCallback, useEffect, useState } from 'react'
import { session } from '../session'
import { fileMeta, knownMeta, type FileMeta } from './files'

/**
 * Opening the chat's files: the agent doesn't preview them itself, it opens the file viewer
 * package in a shell modal (`previewFiles` from `@brxsys/client`), which streams them from the
 * file store. Without a viewer installed, `previewFiles` opens or downloads the file instead.
 */

/** A file store file to open: its id, and what's known of it already (e.g. an attachment's). */
export type StoreFile = { id: string; name?: string; contentType?: string; size?: number }

/** The file as the viewer takes it: what the store's `/meta` says, else what's known of it. */
async function previewFile(file: StoreFile): Promise<PreviewFile> {
  const complete = file.name !== undefined && file.contentType !== undefined && file.size !== undefined
  const meta = complete ? null : (knownMeta(file.id) ?? (await fileMeta(file.id)))
  return {
    src: `/api/files/${file.id}`,
    name: meta?.filename ?? (file.name?.trim() || file.id),
    contentType: meta?.content_type ?? file.contentType,
    size: meta?.size ?? file.size,
  }
}

/** The preview being opened or shown, so a double click doesn't stack a second viewer on it. */
let opening: Promise<void> | null = null

/**
 * Opens `files` in the file viewer, starting at `index`, to go through them with ←/→. Call it from
 * a click. While a preview is opening or open, another call does nothing and gets that one's
 * promise.
 */
export function openFiles(files: StoreFile[], index = 0): Promise<void> {
  if (opening) return opening
  const current = Promise.all(files.map(previewFile))
    .then((preview) => previewFiles(session, preview, index))
    .finally(() => {
      if (opening === current) opening = null
    })
  opening = current
  return current
}

/** `openFiles`, telling the user when it fails. */
export function useOpenFiles(): (files: StoreFile[], index?: number) => void {
  const toast = useToast()
  return useCallback(
    (files: StoreFile[], index = 0) => {
      openFiles(files, index).catch((err: unknown) =>
        toast({
          tone: 'rose',
          message: `Couldn't open ${files[index]?.name ?? 'the file'}: ${err instanceof Error ? err.message : String(err)}`,
        }),
      )
    },
    [toast],
  )
}

/** A file's meta from the store: `undefined` while it's read, `null` when it can't be. */
export function useFileMeta(id: string): FileMeta | null | undefined {
  const [meta, setMeta] = useState<{ id: string; meta: FileMeta | null | undefined }>(() => ({
    id,
    meta: knownMeta(id) ?? undefined,
  }))
  useEffect(() => {
    let live = true
    fileMeta(id).then((found) => live && setMeta({ id, meta: found }))
    return () => {
      live = false
    }
  }, [id])
  return meta.id === id ? meta.meta : (knownMeta(id) ?? undefined)
}
