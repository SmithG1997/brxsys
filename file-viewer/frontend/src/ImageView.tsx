import { IconButton } from '@brxsys/ui-kit'
import { Maximize, ZoomIn, ZoomOut } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState } from 'react'
import type { ViewerFile } from './files'
import { fetchBlob, useLoad } from './load'
import { LoadFailed, Loading } from './States'

const MAX_SCALE = 16
/** The smallest zoom, unless the fit is smaller still. */
const MIN_SCALE = 0.05
const STEP = 1.25
/** Two taps this close in time (ms) and space (px) are a double tap. */
const DOUBLE_TAP_MS = 300
const DOUBLE_TAP_PX = 30

/** The image's natural size and how it's placed: `x`, `y` in px of the stage, `scale` 1 = 100%. */
type View = { width: number; height: number; scale: number; x: number; y: number; fit: boolean }

/**
 * An image with zoom (wheel, pinch, buttons, `+`/`-`, double-click or double-tap for fit/100%) and
 * pan (drag) when zoomed. The transform is set on the element directly, so a frame of a gesture
 * re-renders nothing.
 */
export function ImageView({
  file,
  onSize,
  onZoomed,
}: {
  file: ViewerFile
  onSize: (size: number) => void
  /** Whether the image is zoomed in past the fit: dragging pans it then. */
  onZoomed: (zoomed: boolean) => void
}) {
  const [loaded, retry] = useLoad(
    file.src,
    async (signal) => {
      const blob = await fetchBlob(file, signal)
      return { size: blob.size, url: URL.createObjectURL(blob) }
    },
    // Revoked once it's no longer shown.
    (value) => URL.revokeObjectURL(value.url),
  )
  const size = loaded.status === 'ready' ? loaded.value.size : null
  const url = loaded.status === 'ready' ? loaded.value.url : null
  /** The object URL that failed to decode, if any. */
  const [brokenUrl, setBrokenUrl] = useState<string | null>(null)

  useEffect(() => {
    if (size !== null) onSize(size)
  }, [size, onSize])

  if (loaded.status === 'error') return <LoadFailed error={loaded.error} onRetry={retry} />
  if (url && brokenUrl === url) {
    return (
      <LoadFailed
        error={new Error('The image can’t be drawn.')}
        onRetry={() => {
          setBrokenUrl(null)
          retry()
        }}
      />
    )
  }
  if (!url) return <Loading />
  return <ZoomableImage url={url} name={file.name} onZoomed={onZoomed} onBroken={() => setBrokenUrl(url)} />
}

function ZoomableImage({
  url,
  name,
  onZoomed,
  onBroken,
}: {
  url: string
  name: string
  onZoomed: (zoomed: boolean) => void
  onBroken: () => void
}) {
  const stage = useRef<HTMLDivElement>(null)
  const image = useRef<HTMLImageElement>(null)
  const label = useRef<HTMLSpanElement>(null)
  const view = useRef<View | null>(null)

  const fitScale = useCallback((v: View) => {
    const box = stage.current
    if (!box || !v.width || !v.height) return 1
    return Math.min(box.clientWidth / v.width, box.clientHeight / v.height, 1)
  }, [])

  /** Puts the image where `view` says, keeping it on screen, and shows the zoom level. */
  const apply = useCallback(() => {
    const v = view.current
    const box = stage.current
    const img = image.current
    if (!v || !box || !img) return
    const width = v.width * v.scale
    const height = v.height * v.scale
    v.x = width <= box.clientWidth ? (box.clientWidth - width) / 2 : clamp(v.x, box.clientWidth - width, 0)
    v.y = height <= box.clientHeight ? (box.clientHeight - height) / 2 : clamp(v.y, box.clientHeight - height, 0)
    img.style.transform = `translate(${v.x}px, ${v.y}px) scale(${v.scale})`
    if (label.current) label.current.textContent = `${Math.round(v.scale * 100)}%`
    onZoomed(v.scale > fitScale(v) + 1e-3)
  }, [fitScale, onZoomed])

  const fit = useCallback(() => {
    const v = view.current
    if (!v) return
    v.scale = fitScale(v)
    v.fit = true
    apply()
  }, [apply, fitScale])

  /** Zooms to `scale` keeping the point (`cx`, `cy`) of the stage where it is; the centre by default. */
  const zoomTo = useCallback(
    (scale: number, cx?: number, cy?: number) => {
      const v = view.current
      const box = stage.current
      if (!v || !box) return
      const px = cx ?? box.clientWidth / 2
      const py = cy ?? box.clientHeight / 2
      const next = clamp(scale, Math.min(MIN_SCALE, fitScale(v)), MAX_SCALE)
      v.x = px - ((px - v.x) * next) / v.scale
      v.y = py - ((py - v.y) * next) / v.scale
      v.scale = next
      v.fit = false
      apply()
    },
    [apply, fitScale],
  )

  /** Fit ↔ 100% (or twice the fit, for an image that fits at 100%), at the point. */
  const toggle = useCallback(
    (cx?: number, cy?: number) => {
      const v = view.current
      if (!v) return
      const fitted = Math.abs(v.scale - fitScale(v)) < 1e-3
      if (!fitted) return fit()
      zoomTo(fitScale(v) < 1 - 1e-3 ? 1 : 2 * v.scale, cx, cy)
    },
    [fit, fitScale, zoomTo],
  )

  const onLoad = () => {
    const img = image.current
    if (!img) return
    view.current = { width: img.naturalWidth, height: img.naturalHeight, scale: 1, x: 0, y: 0, fit: true }
    fit()
    img.classList.add('fv-image--ready')
  }

  // The fit follows the stage's size (rotating a phone, resizing the window).
  useEffect(() => {
    const box = stage.current
    if (!box) return
    const observer = new ResizeObserver(() => (view.current?.fit ? fit() : apply()))
    observer.observe(box)
    return () => observer.disconnect()
  }, [apply, fit])

  // Wheel and gestures, as native listeners: the wheel's default (scrolling the page) must be
  // prevented, which React's passive wheel listener can't.
  useEffect(() => {
    const box = stage.current
    if (!box) return
    const point = (event: { clientX: number; clientY: number }) => {
      const rect = box.getBoundingClientRect()
      return { x: event.clientX - rect.left, y: event.clientY - rect.top }
    }
    const onWheel = (event: WheelEvent) => {
      const v = view.current
      if (!v) return
      event.preventDefault()
      const lines = event.deltaMode === WheelEvent.DOM_DELTA_LINE
      const factor = Math.exp(-event.deltaY * (lines ? 0.05 : 0.002))
      const { x, y } = point(event)
      zoomTo(v.scale * factor, x, y)
    }

    const pointers = new Map<number, { x: number; y: number }>()
    let pinch: { distance: number; scale: number } | null = null
    let lastTap: { at: number; x: number; y: number } | null = null
    let moved = false
    /** Phones may send a dblclick for a double tap too, which the taps already toggled. */
    let lastPointerType = 'mouse'
    const distance = () => {
      const [a, b] = [...pointers.values()]
      return Math.hypot(a.x - b.x, a.y - b.y)
    }
    const middle = () => {
      const [a, b] = [...pointers.values()]
      return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }
    }
    const onDown = (event: PointerEvent) => {
      lastPointerType = event.pointerType
      if (!view.current || (event.pointerType === 'mouse' && event.button !== 0)) return
      box.setPointerCapture(event.pointerId)
      pointers.set(event.pointerId, point(event))
      moved = false
      if (pointers.size === 2) pinch = { distance: distance(), scale: view.current.scale }
      if (pointers.size === 1) box.classList.add('fv-image-stage--dragging')
    }
    const onMove = (event: PointerEvent) => {
      const v = view.current
      const last = pointers.get(event.pointerId)
      if (!v || !last) return
      const now = point(event)
      if (Math.hypot(now.x - last.x, now.y - last.y) > 2) moved = true
      if (pointers.size === 2 && pinch) {
        const before = middle()
        pointers.set(event.pointerId, now)
        const after = middle()
        // Pan with the fingers' middle, then zoom around it.
        v.x += after.x - before.x
        v.y += after.y - before.y
        zoomTo((pinch.scale * distance()) / Math.max(pinch.distance, 1), after.x, after.y)
        return
      }
      pointers.set(event.pointerId, now)
      if (pointers.size === 1 && v.scale > fitScale(v) + 1e-3) {
        v.x += now.x - last.x
        v.y += now.y - last.y
        v.fit = false
        apply()
      }
    }
    const onUp = (event: PointerEvent) => {
      if (!pointers.delete(event.pointerId)) return
      if (pointers.size < 2) pinch = null
      if (pointers.size === 0) box.classList.remove('fv-image-stage--dragging')
      // Double tap: touch has no dblclick worth trusting.
      if (event.pointerType !== 'touch' || moved || event.type === 'pointercancel') return
      const at = point(event)
      if (lastTap && event.timeStamp - lastTap.at < DOUBLE_TAP_MS && Math.hypot(at.x - lastTap.x, at.y - lastTap.y) < DOUBLE_TAP_PX) {
        lastTap = null
        toggle(at.x, at.y)
      } else {
        lastTap = { at: event.timeStamp, ...at }
      }
    }
    const onDoubleClick = (event: MouseEvent) => {
      if (lastPointerType === 'touch') return
      const { x, y } = point(event)
      toggle(x, y)
    }
    box.addEventListener('wheel', onWheel, { passive: false })
    box.addEventListener('pointerdown', onDown)
    box.addEventListener('pointermove', onMove)
    box.addEventListener('pointerup', onUp)
    box.addEventListener('pointercancel', onUp)
    box.addEventListener('dblclick', onDoubleClick)
    return () => {
      box.removeEventListener('wheel', onWheel)
      box.removeEventListener('pointerdown', onDown)
      box.removeEventListener('pointermove', onMove)
      box.removeEventListener('pointerup', onUp)
      box.removeEventListener('pointercancel', onUp)
      box.removeEventListener('dblclick', onDoubleClick)
    }
  }, [apply, fitScale, toggle, zoomTo])

  // `+`/`-` zoom, `0` fits.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return
      const target = event.target as HTMLElement | null
      if (target?.closest('input, textarea, select, [contenteditable="true"]')) return
      const v = view.current
      if (!v) return
      if (event.key === '+' || event.key === '=') zoomTo(v.scale * STEP)
      else if (event.key === '-' || event.key === '_') zoomTo(v.scale / STEP)
      else if (event.key === '0') fit()
      else return
      event.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [fit, zoomTo])

  return (
    <div className="fv-image">
      <div ref={stage} className="fv-image-stage" data-testid="image-stage">
        <img
          ref={image}
          className="fv-image-img"
          src={url}
          alt={name}
          draggable={false}
          onLoad={onLoad}
          onError={onBroken}
        />
      </div>
      <div className="fv-toolbar" role="toolbar" aria-label="Zoom">
        <IconButton size="sm" variant="ghost" label="Zoom out" icon={<ZoomOut />} onClick={() => view.current && zoomTo(view.current.scale / STEP)} />
        <span ref={label} className="fv-zoom" data-testid="zoom-level" aria-live="polite">
          100%
        </span>
        <IconButton size="sm" variant="ghost" label="Zoom in" icon={<ZoomIn />} onClick={() => view.current && zoomTo(view.current.scale * STEP)} />
        <IconButton size="sm" variant="ghost" label="Fit" icon={<Maximize />} onClick={fit} />
      </div>
    </div>
  )
}

function clamp(value: number, min: number, max: number) {
  return Math.min(Math.max(value, min), max)
}
