import { AlertCircle, FileText, X } from '@brxsys/ui-kit/icons'
import type { FileBlock } from '../api'
import { IMAGE_TYPES, formatSize, type Attachment } from './attachments'
import { FileChip } from './FileChip'
import { FileImage } from './Markdown'
import { useOpenFiles, type StoreFile } from './preview'

/** The composer's chips: name, size and progress, the error of a failed upload, and × to remove. */
export function AttachmentChips({ items, onRemove }: { items: Attachment[]; onRemove: (key: number) => void }) {
  if (items.length === 0) return null
  return (
    <ul className="chat-attachments" aria-label="Attached files">
      {items.map((item) => (
        <li
          key={item.key}
          className={`chat-attachment chat-attachment--${item.status}`}
          title={item.error ? `${item.name}: ${item.error}` : item.name}
        >
          {item.status === 'failed' ? <AlertCircle aria-hidden /> : <FileText aria-hidden />}
          <span className="chat-attachment-text">
            <span className="chat-attachment-name">{item.name}</span>
            <span className="chat-attachment-detail">
              {item.status === 'failed'
                ? item.error
                : item.status === 'uploading'
                  ? `${formatSize(item.size)} · ${Math.round(item.progress * 100)}%`
                  : formatSize(item.size)}
            </span>
          </span>
          {item.status === 'uploading' && (
            <span
              className="chat-attachment-progress"
              role="progressbar"
              aria-label={`Uploading ${item.name}`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(item.progress * 100)}
              style={{ width: `${item.progress * 100}%` }}
            />
          )}
          <button
            type="button"
            className="chat-attachment-remove"
            aria-label={`Remove ${item.name}`}
            onPointerDown={(event) => event.preventDefault()}
            onClick={(event) => {
              event.stopPropagation()
              // From the keyboard (no clicks counted), focus goes on to the next chip's ×, the
              // previous one's, or the text, instead of being lost with the removed button.
              if (event.detail === 0) {
                const chip = event.currentTarget.closest('li')
                const next = chip?.nextElementSibling ?? chip?.previousElementSibling
                const target =
                  next?.querySelector<HTMLElement>('.chat-attachment-remove') ??
                  chip?.closest('.chat-composer')?.querySelector<HTMLElement>('textarea')
                target?.focus()
              }
              onRemove(item.key)
            }}
          >
            <X aria-hidden />
          </button>
        </li>
      ))}
    </ul>
  )
}

/** The files of a message, in its bubble's place: images as thumbnails, other files as chips.
 * Either opens the file viewer with the message's files. */
export function MessageFiles({ files, pending = false }: { files: FileBlock[]; pending?: boolean }) {
  const open = useOpenFiles()
  if (files.length === 0) return null
  const stored: StoreFile[] = files.map((file) => ({
    id: file.file_id,
    name: file.filename,
    contentType: file.content_type,
    size: file.size,
  }))
  return (
    <div className={`chat-files${pending ? ' chat-files--pending' : ''}`}>
      {files.map((file, index) =>
        IMAGE_TYPES.has(file.content_type.split(';')[0].trim().toLowerCase()) ? (
          <span key={`${file.file_id}-${index}`} className="chat-file-thumb">
            <FileImage key={file.file_id} id={file.file_id} alt={file.filename} onOpen={() => open(stored, index)} />
          </span>
        ) : (
          <FileChip
            key={`${file.file_id}-${index}`}
            id={file.file_id}
            name={file.filename}
            contentType={file.content_type}
            size={file.size}
            onOpen={() => open(stored, index)}
          />
        ),
      )}
    </div>
  )
}
