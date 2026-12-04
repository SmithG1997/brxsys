import { getModal } from '@brxsys/client'
import { Button, IconButton, cx, formatBytes } from '@brxsys/ui-kit'
import { ChevronLeft, ChevronRight, Download, ExternalLink } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { fullPageUrl, kindOf, refuseSrc, type ViewerFile } from './files'
import { ImageView } from './ImageView'
import { download, errorMessage, fileSize } from './load'
import { MediaView } from './MediaView'
import { OtherView } from './OtherView'
import { PdfView } from './PdfView'
import { TextView } from './TextView'
import { Problem } from './States'

/** How far a finger must travel sideways to go to the next file, in px. */
const SWIPE_MIN = 60

/**
 * The viewer: a top bar (name, size, Download, Open in new tab, and ←/→ with several files) over
 * the file, shown by its kind. `inModal`: shown in a shell modal, whose × sits at the top right.
 */
export function Viewer({ files, initialIndex, inModal }: { files: ViewerFile[]; initialIndex: number; inModal: boolean }) {
  const [index, setIndex] = useState(initialIndex)
  const [size, setSize] = useState<number | null>(null)
  const [downloadError, setDownloadError] = useState<string | null>(null)
  const [downloading, setDownloading] = useState(false)
  /** Set by a view that uses horizontal drags itself (a zoomed image): no swiping then. */
  const swipeBlocked = useRef(false)
  const file = files[index]
  const refused = refuseSrc(file.src)
  const kind = kindOf(file)
  const count = files.length

  const go = useCallback(
    (step: number) => {
      if (count < 2) return
      setIndex((current) => (current + step + count) % count)
      setSize(null)
      setDownloadError(null)
      swipeBlocked.current = false
    },
    [count],
  )
  const onZoomed = useCallback((zoomed: boolean) => {
    // Dragging pans a zoomed image instead of swiping to the next file.
    swipeBlocked.current = zoomed
  }, [])

  // Views that don't load the bytes themselves: the size from the system's headers.
  const asksSize = !refused && (kind === 'video' || kind === 'audio' || kind === 'other')
  useEffect(() => {
    if (!asksSize) return
    const controller = new AbortController()
    fileSize(file, controller.signal).then(
      (found) => {
        if (found !== null && !controller.signal.aborted) setSize(found)
      },
      () => {},
    )
    return () => controller.abort()
  }, [file, asksSize])

  useEffect(() => {
    getModal()?.setTitle(file.name)
    if (!inModal) document.title = file.name
  }, [file, inModal])

  // ←/→ through the files, unless a control that uses the arrows has focus.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
      const target = event.target as HTMLElement | null
      if (target?.closest('input, textarea, select, video, audio, [contenteditable="true"]')) return
      event.preventDefault()
      go(event.key === 'ArrowLeft' ? -1 : 1)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [go])

  // Swipe on touch screens.
  const touch = useRef<{ id: number; x: number; y: number; at: number } | null>(null)
  const onPointerDown = (event: ReactPointerEvent) => {
    if (event.pointerType !== 'touch') return
    // A second finger makes it a pinch, not a swipe, even when the first one travelled.
    touch.current = event.isPrimary
      ? { id: event.pointerId, x: event.clientX, y: event.clientY, at: event.timeStamp }
      : null
  }
  const onPointerUp = (event: ReactPointerEvent) => {
    const start = touch.current
    if (!start || start.id !== event.pointerId) return
    touch.current = null
    if (swipeBlocked.current || count < 2) return
    const dx = event.clientX - start.x
    const dy = event.clientY - start.y
    if (Math.abs(dx) >= SWIPE_MIN && Math.abs(dy) < Math.abs(dx) / 2 && event.timeStamp - start.at < 800) {
      go(dx < 0 ? 1 : -1)
    }
  }

  const onDownload = async () => {
    setDownloadError(null)
    setDownloading(true)
    try {
      await download(file)
    } catch (err) {
      setDownloadError(`Couldn't download: ${errorMessage(err)}`)
    } finally {
      setDownloading(false)
    }
  }

  // The bytes the view loaded (or the system says) over what the opener passed.
  const shownSize = size ?? file.size ?? null
  const view = refused ? (
    <Problem title="This file can't be shown here" description={refused} />
  ) : kind === 'image' ? (
    <ImageView file={file} onSize={setSize} onZoomed={onZoomed} />
  ) : kind === 'video' || kind === 'audio' ? (
    <MediaView file={file} kind={kind} />
  ) : kind === 'pdf' ? (
    <PdfView file={file} onSize={setSize} />
  ) : kind === 'text' ? (
    <TextView file={file} size={shownSize} onSize={setSize} onDownload={onDownload} />
  ) : (
    <OtherView file={file} size={shownSize} onDownload={onDownload} downloading={downloading} />
  )

  return (
    <div className={cx('fv', inModal && 'fv--modal')}>
      <header className={cx('fv-bar', count > 1 && 'fv-bar--nav')}>
        <div className="fv-title">
          <span className="fv-name" title={file.name}>
            {file.name}
          </span>
          {shownSize !== null && <span className="fv-size">{formatBytes(shownSize)}</span>}
        </div>
        {count > 1 && (
          <div className="fv-nav">
            <IconButton size="sm" variant="ghost" label="Previous file" icon={<ChevronLeft />} onClick={() => go(-1)} />
            <span className="fv-count" aria-live="polite">
              {index + 1} / {count}
            </span>
            <IconButton size="sm" variant="ghost" label="Next file" icon={<ChevronRight />} onClick={() => go(1)} />
          </div>
        )}
        <div className="fv-actions">
          {!refused && (
            <Button
              size="sm"
              variant="ghost"
              icon={<Download />}
              loading={downloading}
              onClick={() => void onDownload()}
              aria-label="Download"
              className="fv-action"
            >
              <span className="fv-action-label">Download</span>
            </Button>
          )}
          {inModal && !refused && (
            <a
              className="bx-button bx-button--ghost bx-button--sm fv-action"
              href={fullPageUrl(file)}
              target="_blank"
              rel="noopener"
              aria-label="Open in new tab"
              title="Open in new tab"
            >
              <ExternalLink />
              <span className="fv-action-label">Open in new tab</span>
            </a>
          )}
        </div>
      </header>
      {downloadError && (
        <p className="fv-bar-error" role="alert">
          {downloadError}
        </p>
      )}
      <main className="fv-stage" onPointerDown={onPointerDown} onPointerUp={onPointerUp} onPointerCancel={() => (touch.current = null)}>
        {/* A new view per file: nothing of the last one (zoom, scroll, object URLs) is kept. */}
        <div className="fv-view" key={`${index}:${file.src}`}>
          {view}
        </div>
      </main>
    </div>
  )
}
