import { Toggle } from '@brxsys/ui-kit'
import { useEffect, useMemo, useState, type CSSProperties } from 'react'
import { TEXT_MAX_BYTES, type ViewerFile } from './files'
import { fetchBlob, TooLargeError, useLoad } from './load'
import { OtherView } from './OtherView'
import { LoadFailed, Loading } from './States'

/** Lines are drawn in blocks of this many, which the browser skips laying out while off screen. */
const BLOCK = 400
const WRAP_KEY = 'file-viewer.wrap'

/** Text in monospace, with line numbers and a wrapping toggle. At most `TEXT_MAX_BYTES`. */
export function TextView({
  file,
  size,
  onSize,
  onDownload,
}: {
  file: ViewerFile
  /** Bytes, when known. */
  size: number | null
  onSize: (size: number) => void
  onDownload: () => Promise<void>
}) {
  const [loaded, retry] = useLoad(file.src, async (signal) => {
    const blob = await fetchBlob(file, signal, TEXT_MAX_BYTES)
    return { size: blob.size, text: await blob.text() }
  })
  const [wrap, setWrap] = useState(() => readWrap())
  const value = loaded.status === 'ready' ? loaded.value : null

  const tooLarge = loaded.status === 'error' && loaded.error instanceof TooLargeError ? loaded.error : null
  useEffect(() => {
    if (value) onSize(value.size)
    else if (tooLarge?.size != null) onSize(tooLarge.size)
  }, [value, tooLarge, onSize])

  const blocks = useMemo(() => {
    if (!value) return []
    const lines = value.text.replace(/\r\n?/g, '\n').split('\n')
    // A final newline ends the last line rather than starting an empty one.
    if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop()
    const result: { start: number; lines: string[] }[] = []
    for (let start = 0; start < lines.length; start += BLOCK) {
      result.push({ start, lines: lines.slice(start, start + BLOCK) })
    }
    return result
  }, [value])

  if (loaded.status === 'error') {
    if (loaded.error instanceof TooLargeError) {
      return (
        <OtherView file={file} size={size} onDownload={onDownload} note="Too large to show as text (over 2 MB)." />
      )
    }
    return <LoadFailed error={loaded.error} onRetry={retry} />
  }
  if (!value) return <Loading />

  const digits = String(blocks.reduce((count, block) => count + block.lines.length, 0)).length
  return (
    <div className="fv-text">
      <div className="fv-text-tools">
        <Toggle
          checked={wrap}
          onChange={(event) => {
            setWrap(event.target.checked)
            saveWrap(event.target.checked)
          }}
          label="Wrap lines"
        />
      </div>
      <div
        className={wrap ? 'fv-text-body fv-text-body--wrap' : 'fv-text-body'}
        style={{ '--fv-gutter': `${digits + 2}ch` } as CSSProperties}
        tabIndex={0}
        data-testid="text-body"
      >
        {blocks.map((block) => (
          <div key={block.start} className="fv-text-block">
            {block.lines.map((line, i) => (
              <div key={i} className="fv-line">
                <span className="fv-line-number" aria-hidden>
                  {block.start + i + 1}
                </span>
                <span className="fv-line-text">{line}</span>
              </div>
            ))}
          </div>
        ))}
      </div>
    </div>
  )
}

function readWrap(): boolean {
  try {
    return localStorage.getItem(WRAP_KEY) !== '0'
  } catch {
    return true
  }
}

function saveWrap(wrap: boolean) {
  try {
    localStorage.setItem(WRAP_KEY, wrap ? '1' : '0')
  } catch {
    // Still applied for this view.
  }
}
