import { Button, cx, Textarea } from '@brxsys/ui-kit'
import { Paperclip } from '@brxsys/ui-kit/icons'
import { useRef, useState, type ReactNode } from 'react'
import { api, attachmentUrl } from './api'
import { Markdown } from './Markdown'

type Props = {
  value: string
  onChange: (value: string) => void
  /** Pasted, dropped and picked files are uploaded to this task. */
  taskId: number
  placeholder?: string
  rows?: number
  autoFocus?: boolean
  /** Buttons next to Write/Preview, e.g. Save and Cancel. */
  actions?: ReactNode
  onError: (message: string) => void
  /** Ctrl/Cmd+Enter. */
  onSubmit?: () => void
  label: string
}

/**
 * Markdown with a preview. Images and files pasted, dropped or attached are uploaded to the task
 * and linked where the cursor is: images inline, others as links.
 */
export function MarkdownEditor({ value, onChange, taskId, placeholder, rows = 6, autoFocus, actions, onError, onSubmit, label }: Props) {
  const [preview, setPreview] = useState(false)
  const [uploading, setUploading] = useState(0)
  const [dragOver, setDragOver] = useState(false)
  const area = useRef<HTMLTextAreaElement>(null)
  const picker = useRef<HTMLInputElement>(null)
  // The latest text, for inserting after an upload that finished while the user kept typing.
  const latest = useRef(value)
  latest.current = value

  const upload = async (files: File[]) => {
    if (!files.length) return
    const at = area.current?.selectionStart ?? latest.current.length
    setUploading((count) => count + files.length)
    const links: string[] = []
    for (const file of files) {
      try {
        const attachment = await api.upload(taskId, file)
        const name = attachment.filename.replace(/[[\]]/g, '')
        const url = attachmentUrl(attachment.id)
        links.push(file.type.startsWith('image/') ? `![${name}](${url})` : `[${name}](${url})`)
      } catch (err) {
        onError(err instanceof Error ? err.message : String(err))
      } finally {
        setUploading((count) => count - 1)
      }
    }
    if (!links.length) return
    const text = latest.current
    const before = text.slice(0, at)
    const gap = before && !before.endsWith('\n') ? '\n' : ''
    onChange(`${before}${gap}${links.join('\n')}\n${text.slice(at)}`)
    setPreview(false)
  }

  return (
    <div className={cx('md-editor', dragOver && 'md-editor--drop')}>
      <div className="md-editor-bar">
        <div className="md-tabs" role="tablist" aria-label={`${label} mode`}>
          <button type="button" role="tab" aria-selected={!preview} onClick={() => setPreview(false)}>
            Write
          </button>
          <button type="button" role="tab" aria-selected={preview} onClick={() => setPreview(true)}>
            Preview
          </button>
        </div>
        <Button size="sm" variant="ghost" icon={<Paperclip />} loading={uploading > 0} onClick={() => picker.current?.click()}>
          {uploading > 0 ? 'Uploading…' : 'Attach'}
        </Button>
        <input
          ref={picker}
          type="file"
          multiple
          hidden
          aria-label="Attach files"
          onChange={(event) => {
            void upload([...(event.target.files ?? [])])
            event.target.value = ''
          }}
        />
      </div>
      {preview ? (
        <div className="md-preview">{value.trim() ? <Markdown text={value} /> : <p className="muted">Nothing to preview.</p>}</div>
      ) : (
        <Textarea
          ref={area}
          rows={rows}
          value={value}
          autoFocus={autoFocus}
          placeholder={placeholder}
          aria-label={label}
          onChange={(event) => onChange(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && onSubmit) {
              event.preventDefault()
              onSubmit()
            }
          }}
          onPaste={(event) => {
            const files = [...event.clipboardData.files]
            if (files.length) {
              event.preventDefault()
              void upload(files)
            }
          }}
          onDragOver={(event) => {
            if (event.dataTransfer.types.includes('Files')) {
              event.preventDefault()
              setDragOver(true)
            }
          }}
          onDragLeave={() => setDragOver(false)}
          onDrop={(event) => {
            setDragOver(false)
            const files = [...event.dataTransfer.files]
            if (files.length) {
              event.preventDefault()
              void upload(files)
            }
          }}
        />
      )}
      <div className="md-editor-footer">
        <span className="muted">Markdown. Paste or drop images and files.</span>
        {actions && <div className="md-editor-actions">{actions}</div>}
      </div>
    </div>
  )
}
