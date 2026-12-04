import { File, FileArchive, FileText, FileX, Film, Image as ImageIcon, Music } from '@brxsys/ui-kit/icons'
import { formatSize } from './attachments'

/** An icon for a file's kind, by its content type. */
export function FileKindIcon({ contentType }: { contentType?: string }) {
  const type = (contentType ?? '').split(';')[0].trim().toLowerCase()
  if (type.startsWith('image/')) return <ImageIcon aria-hidden />
  if (type.startsWith('video/')) return <Film aria-hidden />
  if (type.startsWith('audio/')) return <Music aria-hidden />
  if (type.startsWith('text/') || type === 'application/pdf' || type.includes('document') || type === 'application/msword') {
    return <FileText aria-hidden />
  }
  if (/zip|tar|compressed|x-7z|rar|gzip/.test(type)) return <FileArchive aria-hidden />
  return <File aria-hidden />
}

/**
 * A file store file as a chip: an icon for its kind, its name and size. A click opens it in the
 * file viewer (`onOpen`); so does a middle click, since the bare URL in a new tab would be refused
 * without the user's token. `inline` for one in a reply's text.
 */
export function FileChip({
  id,
  name,
  contentType,
  size,
  onOpen,
  inline = false,
}: {
  id: string
  name: string
  contentType?: string
  size?: number
  onOpen: () => void
  inline?: boolean
}) {
  return (
    <a
      className={`chat-file${inline ? ' chat-file--inline' : ''}`}
      href={`/api/files/${id}`}
      title={contentType ? `${name} (${contentType})` : name}
      onClick={(event) => {
        event.preventDefault()
        onOpen()
      }}
      onAuxClick={(event) => {
        if (event.button !== 1) return
        event.preventDefault()
        onOpen()
      }}
      onKeyDown={(event) => {
        // Enter opens it as a link's click; Space too, as on the image buttons.
        if (event.key !== ' ') return
        event.preventDefault()
        onOpen()
      }}
    >
      <FileKindIcon contentType={contentType} />
      <span className="chat-file-text">
        <span className="chat-file-name">{name}</span>
        {size !== undefined && <span className="chat-file-size">{formatSize(size)}</span>}
      </span>
    </a>
  )
}

/** A file store file that isn't there any more (its meta is a 404): a chip that doesn't open. */
export function MissingFileChip({ name, inline = false }: { name: string; inline?: boolean }) {
  return (
    <span
      className={`chat-file chat-file--missing${inline ? ' chat-file--inline' : ''}`}
      title={`${name} isn't available`}
    >
      <FileX aria-hidden />
      <span className="chat-file-text">
        <span className="chat-file-name">{name}</span>
        <span className="chat-file-size">unavailable</span>
      </span>
    </span>
  )
}
