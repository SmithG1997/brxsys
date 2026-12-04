import { IconButton } from '@brxsys/ui-kit'
import { MoveHorizontal, ZoomIn, ZoomOut } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react'
import type { ViewerFile } from './files'
import { fetchBlob, useLoad } from './load'
import type { PDFDocumentProxy, RenderTask } from './pdf'
import { LoadFailed, Loading } from './States'

/** PDF units are points (1/72 in); CSS pixels are 1/96 in. At 100% a page is its printed size. */
const CSS_PER_POINT = 96 / 72
const MIN_ZOOM = 0.25
const MAX_ZOOM = 5
const STEP = 1.25
/** Room around the pages, in px. */
const PAD = 16
/** Pages this far outside the view (a share of its height) are drawn ahead of scrolling to them. */
const AHEAD = '150% 0px'

type Loaded = { doc: PDFDocumentProxy; pages: { width: number; height: number }[]; size: number; destroy: () => Promise<void> }

/**
 * A PDF with pdf.js, loaded on first use. Pages are drawn as they come near the view, at the
 * screen's pixel density, and dropped again when far from it. Page n/m, zoom in/out and fit width.
 */
export function PdfView({ file, onSize }: { file: ViewerFile; onSize: (size: number) => void }) {
  const [loaded, retry] = useLoad<Loaded>(
    file.src,
    async (signal) => {
      const [blob, pdf] = await Promise.all([fetchBlob(file, signal), import('./pdf')])
      const opened = pdf.openPdf(await blob.arrayBuffer())
      signal.addEventListener('abort', () => void opened.destroy())
      const doc = await opened.promise
      const pages = await Promise.all(
        Array.from({ length: doc.numPages }, async (_, i) => {
          const { width, height } = (await doc.getPage(i + 1)).getViewport({ scale: 1 })
          return { width, height }
        }),
      )
      return { doc, pages, size: blob.size, destroy: opened.destroy }
    },
    (value) => void value.destroy(),
  )

  useEffect(() => {
    if (loaded.status === 'ready') onSize(loaded.value.size)
  }, [loaded, onSize])

  if (loaded.status === 'error') return <LoadFailed error={loaded.error} onRetry={retry} />
  if (loaded.status === 'loading') return <Loading />
  return <Pages doc={loaded.value.doc} pages={loaded.value.pages} />
}

function Pages({ doc, pages }: { doc: PDFDocumentProxy; pages: { width: number; height: number }[] }) {
  const scroller = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(0)
  /** `null`: fit the widest page to the width. */
  const [zoom, setZoom] = useState<number | null>(null)
  const [current, setCurrent] = useState(1)
  const widest = useMemo(() => Math.max(...pages.map((page) => page.width)), [pages])
  const fitZoom = width > 0 ? Math.max((width - 2 * PAD) / (widest * CSS_PER_POINT), 0.05) : 1
  const scale = (zoom ?? fitZoom) * CSS_PER_POINT
  /** Where the view was in the document before a zoom, as a share of its height. */
  const anchor = useRef<number | null>(null)

  useEffect(() => {
    const box = scroller.current
    if (!box) return
    const observer = new ResizeObserver(() => setWidth(box.clientWidth))
    observer.observe(box)
    return () => observer.disconnect()
  }, [])

  const changeZoom = useCallback(
    (next: number | null) => {
      const box = scroller.current
      if (box && box.scrollHeight > 0) anchor.current = (box.scrollTop + box.clientHeight / 2) / box.scrollHeight
      setZoom(next === null ? null : Math.min(Math.max(next, MIN_ZOOM), MAX_ZOOM))
    },
    [],
  )

  // The same place stays in the middle of the view after a zoom.
  useLayoutEffect(() => {
    const box = scroller.current
    if (!box || anchor.current === null) return
    box.scrollTop = anchor.current * box.scrollHeight - box.clientHeight / 2
    anchor.current = null
  }, [scale])

  const onScroll = () => {
    const box = scroller.current
    if (!box) return
    const line = box.scrollTop + box.clientHeight / 3
    let top = PAD
    let page = pages.length
    for (let i = 0; i < pages.length; i++) {
      top += pages[i].height * scale + PAD
      if (top > line) {
        page = i + 1
        break
      }
    }
    setCurrent(page)
  }

  const shownZoom = zoom ?? fitZoom
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return
      if ((event.target as HTMLElement | null)?.closest('input, textarea, select')) return
      if (event.key === '+' || event.key === '=') changeZoom(shownZoom * STEP)
      else if (event.key === '-' || event.key === '_') changeZoom(shownZoom / STEP)
      else if (event.key === '0') changeZoom(null)
      else return
      event.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [changeZoom, shownZoom])

  return (
    <div className="fv-pdf">
      <div ref={scroller} className="fv-pdf-pages" onScroll={onScroll} tabIndex={0} data-testid="pdf-pages">
        {width > 0 &&
          pages.map((page, i) => (
            <PdfPage key={i} doc={doc} number={i + 1} width={page.width * scale} height={page.height * scale} scale={scale} root={scroller} />
          ))}
      </div>
      <div className="fv-toolbar" role="toolbar" aria-label="Pages">
        <span className="fv-zoom fv-page-count" data-testid="page-count">
          {current} / {pages.length}
        </span>
        <IconButton size="sm" variant="ghost" label="Zoom out" icon={<ZoomOut />} onClick={() => changeZoom(shownZoom / STEP)} />
        <span className="fv-zoom" data-testid="zoom-level">
          {Math.round(shownZoom * 100)}%
        </span>
        <IconButton size="sm" variant="ghost" label="Zoom in" icon={<ZoomIn />} onClick={() => changeZoom(shownZoom * STEP)} />
        <IconButton size="sm" variant="ghost" label="Fit width" icon={<MoveHorizontal />} onClick={() => changeZoom(null)} />
      </div>
    </div>
  )
}

/** One page: drawn while it's near the view, at `scale` CSS px per point times the pixel density. */
function PdfPage({
  doc,
  number,
  width,
  height,
  scale,
  root,
}: {
  doc: PDFDocumentProxy
  number: number
  width: number
  height: number
  scale: number
  root: RefObject<HTMLDivElement | null>
}) {
  const holder = useRef<HTMLDivElement>(null)
  const [near, setNear] = useState(false)

  useEffect(() => {
    const element = holder.current
    if (!element) return
    const observer = new IntersectionObserver(([entry]) => setNear(entry.isIntersecting), {
      root: root.current,
      rootMargin: AHEAD,
    })
    observer.observe(element)
    return () => observer.disconnect()
  }, [root])

  useEffect(() => {
    const element = holder.current
    if (!element) return
    if (!near) {
      // Far away: its pixels go, it's drawn again when it comes back.
      element.replaceChildren()
      return
    }
    let task: RenderTask | null = null
    let cancelled = false
    const draw = async () => {
      const page = await doc.getPage(number)
      if (cancelled) return
      const density = window.devicePixelRatio || 1
      const viewport = page.getViewport({ scale: scale * density })
      // Drawn on a new canvas, swapped in when done: the old one stays (stretched) meanwhile.
      const canvas = document.createElement('canvas')
      canvas.width = Math.floor(viewport.width)
      canvas.height = Math.floor(viewport.height)
      canvas.className = 'fv-pdf-canvas'
      task = page.render({ canvas, viewport })
      await task.promise
      if (!cancelled) element.replaceChildren(canvas)
    }
    draw().catch((err: unknown) => {
      if ((err as { name?: string } | null)?.name !== 'RenderingCancelledException' && !cancelled) {
        console.warn(`couldn't draw page ${number}`, err)
      }
    })
    return () => {
      cancelled = true
      task?.cancel()
    }
  }, [doc, number, near, scale])

  return (
    <div
      ref={holder}
      className="fv-pdf-page"
      style={{ width, height }}
      role="img"
      aria-label={`Page ${number}`}
      data-page={number}
    />
  )
}
