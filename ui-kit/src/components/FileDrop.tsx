import { FileText, Upload } from 'lucide-react'
import { useState, type DragEvent, type ReactNode } from 'react'
import { cx } from '../cx'
import { formatBytes } from '../format'
import { IconCircle } from './Badges'

export type FileDropProps = {
  file: File | null
  onFileChange: (file: File) => void
  /** Passed to the file input, e.g. `.brx`. Dropped files aren't filtered by it. */
  accept?: string
  /** Title while no file is chosen. */
  label?: ReactNode
  /** Line under the title while no file is chosen. */
  hint?: ReactNode
  /** Line under the file name; defaults to its size. */
  meta?: ReactNode
  disabled?: boolean
  className?: string
}

/**
 * A file picker that also takes drag and drop. Empty, it's a dashed drop zone; with a file, it
 * shows the name and size with a "Replace" action. Clicking anywhere opens the picker.
 */
export function FileDrop({
  file,
  onFileChange,
  accept,
  label = 'Choose a file',
  hint = 'or drop it here',
  meta,
  disabled = false,
  className,
}: FileDropProps) {
  const [dragging, setDragging] = useState(false)

  const onDrop = (event: DragEvent) => {
    event.preventDefault()
    setDragging(false)
    const dropped = event.dataTransfer.files[0]
    if (dropped && !disabled) onFileChange(dropped)
  }

  return (
    <label
      className={cx(
        'bx-file-drop',
        file && 'bx-file-drop--selected',
        dragging && 'bx-file-drop--active',
        disabled && 'bx-file-drop--disabled',
        className,
      )}
      onDragOver={(event) => {
        event.preventDefault()
        if (!disabled) setDragging(true)
      }}
      onDragLeave={() => setDragging(false)}
      onDrop={onDrop}
    >
      <input
        type="file"
        className="bx-visually-hidden"
        accept={accept}
        disabled={disabled}
        onChange={(event) => {
          const chosen = event.target.files?.[0]
          if (chosen) onFileChange(chosen)
          // Reset, so choosing the same file again still fires a change.
          event.target.value = ''
        }}
      />
      <IconCircle tone="accent" size={file ? 24 : 34}>
        {file ? <FileText /> : <Upload />}
      </IconCircle>
      <span className="bx-file-drop-text">
        <span className="bx-file-drop-title">{file ? file.name : label}</span>
        <span className="bx-file-drop-meta">{file ? (meta ?? formatBytes(file.size)) : hint}</span>
      </span>
      {file && !disabled && <span className="bx-file-drop-action">Replace</span>}
    </label>
  )
}
