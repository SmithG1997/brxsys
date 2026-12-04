import { cx, formatBytes, IconButton } from '@brxsys/ui-kit'
import { Image as ImageIcon, LoaderCircle, Paperclip } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { attachmentUrl, uploadWithProgress, type Attachment } from './api'
import { Markdown } from './Markdown'

type Props = {
  value: string
  onChange: (value: string) => void
  /** Pasted, dropped and picked files are uploaded to this task. */
  taskId: number
  /** The task's files, for the preview's attachments to open with. */
  attachments?: Attachment[]
  placeholder?: string
  /** The text area's height to start with, in lines; it grows with the text. */
  rows?: number
  autoFocus?: boolean
  /** Buttons at the end of the footer, e.g. Save and Cancel. */
  actions?: ReactNode
  onError: (message: string) => void
  /** Ctrl/Cmd+Enter. */
  onSubmit?: () => void
  label: string
  /** The comment box: no Write/Preview, the file buttons in the footer. */
  compact?: boolean
  /** The accent ring of something being edited. */
  focused?: boolean
}

type Upload = { id: number; name: string; size: number; done: number }

let nextUpload = 0

/**
 * Markdown with a preview. Images and files pasted, dropped or picked are uploaded to the task,
 * with their progress shown, and linked where the cursor was: images inline, others as links.
 */
export function MarkdownEditor({ value, onChange, taskId, attachments, placeholder, rows = 6, autoFocus, actions, onError, onSubmit, label, compact, focused }: Props) {
  const [preview, setPreview] = useState(false)
  const [uploads, setUploads] = useState<Upload[]>([])
  const [dragOver, setDragOver] = useState(false)
  const area = useRef<HTMLTextAreaElement>(null)
  const box = useRef<HTMLDivElement>(null)
  const images = useRef<HTMLInputElement>(null)
  const files = useRef<HTMLInputElement>(null)
  // The latest text, for inserting after an upload that finished while the user kept typing.
  const latest = useRef(value)
  latest.current = value

  // When the frame gets shorter while the text has focus (an on-screen keyboard opening), the
  // editor is scrolled back into view with its buttons, so the keyboard doesn't cover them. An
  // editor taller than what's left is left to the browser, which keeps the caret in view.
  useEffect(() => {
    const onResize = () => {
      const editor = box.current
      if (!editor || !editor.contains(document.activeElement)) return
      const height = window.visualViewport?.height ?? window.innerHeight
      if (editor.getBoundingClientRect().height <= height) editor.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    }
    window.addEventListener('resize', onResize)
    window.visualViewport?.addEventListener('resize', onResize)
    return () => {
      window.removeEventListener('resize', onResize)
      window.visualViewport?.removeEventListener('resize', onResize)
    }
  }, [])

  const upload = async (picked: File[]) => {
    if (!picked.length) return
    const at = area.current?.selectionStart ?? latest.current.length
    const links: string[] = []
    await Promise.all(
      picked.map(async (file, index) => {
        const id = nextUpload++
        setUploads((current) => [...current, { id, name: file.name || 'pasted image', size: file.size, done: 0 }])
        try {
          const attachment = await uploadWithProgress(taskId, file, (done) =>
            setUploads((current) => current.map((u) => (u.id === id ? { ...u, done } : u))),
          )
          const name = attachment.filename.replace(/[[\]]/g, '')
          const url = attachmentUrl(attachment.id)
          links[index] = file.type.startsWith('image/') ? `![${name}](${url})` : `[${name}](${url})`
        } catch (err) {
          onError(err instanceof Error ? err.message : String(err))
        } finally {
          setUploads((current) => current.filter((u) => u.id !== id))
        }
      }),
    )
    const added = links.filter(Boolean)
    if (!added.length) return
    const text = latest.current
    const before = text.slice(0, at)
    const gap = before && !before.endsWith('\n') ? '\n' : ''
    onChange(`${before}${gap}${added.join('\n')}\n${text.slice(at)}`)
    setPreview(false)
  }

  const pickers = (
    <>
      <IconButton size="sm" variant="ghost" label="Add images" icon={<ImageIcon />} onClick={() => images.current?.click()} />
      <IconButton size="sm" variant="ghost" label="Attach files" icon={<Paperclip />} onClick={() => files.current?.click()} />
      {[images, files].map((ref, index) => (
        <input
          key={index}
          ref={ref}
          type="file"
          multiple
          hidden
          accept={index === 0 ? 'image/*' : undefined}
          aria-label={index === 0 ? 'Add images' : 'Attach files'}
          onChange={(event) => {
            void upload([...(event.target.files ?? [])])
            event.target.value = ''
          }}
        />
      ))}
    </>
  )

  return (
    <div ref={box} className={cx('md-editor', compact && 'md-editor--compact', focused && 'md-editor--focused', dragOver && 'md-editor--drop')}>
      {!compact && (
        <div className="md-toolbar">
          <div className="segmented" role="tablist" aria-label={`${label} mode`}>
            <button type="button" role="tab" aria-selected={!preview} onClick={() => setPreview(false)}>
              Write
            </button>
            <button type="button" role="tab" aria-selected={preview} onClick={() => setPreview(true)}>
              Preview
            </button>
          </div>
          <div className="md-tools">{pickers}</div>
        </div>
      )}
      <div className="md-body">
        {preview ? (
          <div className="md-preview">{value.trim() ? <Markdown text={value} files={attachments} /> : <p className="muted">Nothing to preview.</p>}</div>
        ) : (
          <textarea
            ref={area}
            className={cx('md-textarea', !compact && 'md-textarea--source')}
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
              const pasted = [...event.clipboardData.files]
              if (pasted.length) {
                event.preventDefault()
                void upload(pasted)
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
              const dropped = [...event.dataTransfer.files]
              if (dropped.length) {
                event.preventDefault()
                void upload(dropped)
              }
            }}
          />
        )}
        {uploads.map((u) => (
          <div key={u.id} className="md-upload" role="status">
            <LoaderCircle aria-hidden className="spin" />
            <div className="md-upload-text">
              <span>
                Uploading {u.name} · {formatBytes(u.size)}
              </span>
              <span className="md-upload-bar" aria-hidden>
                <span style={{ width: `${Math.round(u.done * 100)}%` }} />
              </span>
            </div>
          </div>
        ))}
      </div>
      <div className="md-footer">
        {compact && <div className="md-tools">{pickers}</div>}
        <span className="md-hint">{compact ? 'Markdown · paste images' : 'Paste or drop images and files · ⌘ Enter saves'}</span>
        {actions && <div className="md-actions">{actions}</div>}
      </div>
    </div>
  )
}
