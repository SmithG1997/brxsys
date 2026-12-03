import { Check, Code, Copy, Maximize2, Minimize2, Workflow, X } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode, type SyntheticEvent } from 'react'
import { createPortal } from 'react-dom'
import { copyText } from '../clipboard'
import { useTheme, type Theme } from '../theme'
import { IconButton } from './Button'

/** What Tab can reach in the lightbox. */
const FOCUSABLE = 'button:not(:disabled), [href], [tabindex]:not([tabindex="-1"])'

/** Keeps an event from reaching React parents. */
const stop = (event: SyntheticEvent) => event.stopPropagation()

/**
 * Content full size over the page. Built on <dialog>: Escape, a click anywhere but the content or
 * the buttons closes it. In a portal, since it's opened from inside text. Tab stays on its
 * controls: in a package's iframe, the browser would otherwise move focus out to the shell.
 * `actions` go next to the close button.
 */
export function Lightbox({
  label,
  onClose,
  actions,
  children,
}: {
  label: string
  onClose: () => void
  actions?: ReactNode
  children: ReactNode
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const dialog = ref.current
    if (dialog && !dialog.open) dialog.showModal()
  }, [])
  return createPortal(
    // React events bubble through the portal to the opener's React parents (e.g. a double click
    // that would open the editor of the text around it): none leave the lightbox.
    <dialog
      ref={ref}
      className="bx-lightbox"
      aria-label={label}
      onCancel={(event) => {
        event.preventDefault()
        onClose()
      }}
      // The browser may close it without a cancel event (e.g. a second Escape in a row): follow it.
      onClose={onClose}
      onClick={(event) => {
        stop(event)
        // The second click of the double click that opened it isn't a click to close it.
        if (event.detail > 1) return
        if (!(event.target as Element).closest('.bx-lightbox-content, .bx-lightbox-actions')) onClose()
      }}
      onDoubleClick={stop}
      onMouseDown={stop}
      onMouseUp={stop}
      onPointerDown={stop}
      onPointerUp={stop}
      onTouchStart={stop}
      onTouchEnd={stop}
      onContextMenu={stop}
      onKeyUp={stop}
      onKeyDown={(event) => {
        stop(event)
        if (event.key !== 'Tab') return
        const controls = [...event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)]
        const at = controls.indexOf(document.activeElement as HTMLElement)
        event.preventDefault()
        if (controls.length === 0) return
        const next = at === -1 ? 0 : (at + (event.shiftKey ? -1 : 1) + controls.length) % controls.length
        controls[next].focus()
      }}
    >
      <div className="bx-lightbox-content">{children}</div>
      <div className="bx-lightbox-actions">
        {actions}
        <IconButton className="bx-lightbox-close" label="Close" icon={<X />} onClick={onClose} />
      </div>
    </dialog>,
    document.body,
  )
}

/** A drawn diagram, as an SVG image of its own size. */
type Image = { url: string; width: number; height: number }
/** A drawn diagram, or a diagram Mermaid couldn't draw. */
type Drawn = Image | { failed: true }

/** The lightbox's padding and its content's, around the diagram. */
const LIGHTBOX_INSET = 64
/** A small diagram is shown at most this much bigger than its own size. */
const MAX_UPSCALE = 2

/** The window's size, following it. */
function useViewport() {
  const [size, setSize] = useState(() => ({ width: window.innerWidth, height: window.innerHeight }))
  useEffect(() => {
    const resize = () => setSize({ width: window.innerWidth, height: window.innerHeight })
    window.addEventListener('resize', resize)
    return () => window.removeEventListener('resize', resize)
  }, [])
  return size
}

/**
 * A diagram in the lightbox. One that fits the screen is shown fit to it (up to MAX_UPSCALE). A
 * bigger one is shown at its own size, so its labels can be read, and scrolls; a button switches
 * it to fit the screen for an overview and back.
 */
function FullSizeDiagram({ image, onClose }: { image: Image; onClose: () => void }) {
  const viewport = useViewport()
  const fit = Math.min(
    (viewport.width - LIGHTBOX_INSET) / image.width,
    (viewport.height - LIGHTBOX_INSET) / image.height,
    MAX_UPSCALE,
  )
  const [fitted, setFitted] = useState(false)
  const big = fit < 1
  const scale = big && !fitted ? 1 : Math.max(fit, 0.01)
  return (
    <Lightbox
      label="Diagram"
      onClose={onClose}
      actions={
        big && (
          <IconButton
            label={fitted ? 'Actual size' : 'Fit to screen'}
            icon={fitted ? <Maximize2 /> : <Minimize2 />}
            onClick={() => setFitted((value) => !value)}
          />
        )
      }
    >
      <img
        className="bx-lightbox-image"
        src={image.url}
        alt="Diagram"
        style={{ width: image.width * scale, height: image.height * scale }}
      />
    </Lightbox>
  )
}

/** Wait this long after a block settles before drawing it, so typing in a preview doesn't draw
 * every keystroke. */
const DEBOUNCE_MS = 200
/** Diagrams kept drawn, by theme and source. */
const CACHE_SIZE = 100

const pending = new Map<string, Promise<Drawn>>()
const drawn = new Map<string, Drawn>()
/** Mermaid's configuration is global: one diagram at a time, each with its theme. */
let queue: Promise<unknown> = Promise.resolve()
let nextId = 0

const cacheKey = (source: string, theme: Theme) => `${theme}\n${source}`

function remember(key: string, result: Drawn) {
  drawn.set(key, result)
  pending.delete(key)
  while (drawn.size > CACHE_SIZE) drawn.delete(drawn.keys().next().value as string)
}

/** Mermaid's SVG as an image: an <img> runs no script and no event handler, whatever got into the
 * SVG. Sized by its viewBox, since Mermaid makes it as wide as its container. Mermaid's sanitizer
 * hands it back as HTML (e.g. a label's `<br>` isn't closed), which an SVG image must not be: it's
 * parsed as HTML, in a document that runs and loads nothing, and written back as XML. */
function toImage(svg: string): Drawn {
  const root = new DOMParser().parseFromString(svg, 'text/html').body.firstElementChild
  if (!(root instanceof SVGSVGElement)) return { failed: true }
  const box = (root.getAttribute('viewBox') ?? '').trim().split(/[\s,]+/).map(Number)
  const width = Math.ceil(box[2])
  const height = Math.ceil(box[3])
  if (!(width > 0) || !(height > 0)) return { failed: true }
  root.setAttribute('width', String(width))
  root.setAttribute('height', String(height))
  root.style.removeProperty('max-width')
  const xml = new XMLSerializer().serializeToString(root)
  return { url: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(xml)}`, width, height }
}

async function draw(source: string, theme: Theme): Promise<Drawn> {
  // Its own chunk, loaded the first time a page has a diagram.
  const { default: mermaid } = await import('mermaid')
  mermaid.initialize({
    startOnLoad: false,
    // Labels are sanitized and click handlers ignored.
    securityLevel: 'strict',
    // Throws on an invalid diagram rather than drawing Mermaid's error SVG.
    suppressErrorRendering: true,
    theme: theme === 'dark' ? 'dark' : 'default',
  })
  const id = `bx-mermaid-${++nextId}`
  try {
    const { svg } = await mermaid.render(id, source)
    return toImage(svg)
  } catch {
    return { failed: true }
  } finally {
    // Mermaid draws in temporary elements in <body>, and may leave them behind when it fails.
    for (const leftover of [id, `d${id}`, `i${id}`]) document.getElementById(leftover)?.remove()
  }
}

/** Draws a diagram once for each source and theme, one after the other. */
function drawCached(source: string, theme: Theme): Promise<Drawn> {
  const key = cacheKey(source, theme)
  const done = drawn.get(key)
  if (done) return Promise.resolve(done)
  let promise = pending.get(key)
  if (!promise) {
    promise = queue.then(() => draw(source, theme)).then(
      (result) => {
        remember(key, result)
        return result
      },
      (err: unknown) => {
        // Mermaid's chunk didn't load (e.g. offline): not cached, so a later render tries again.
        pending.delete(key)
        console.warn("Couldn't load Mermaid:", err)
        return { failed: true } as const
      },
    )
    queue = promise
    pending.set(key, promise)
  }
  return promise
}

/**
 * A ```mermaid block of Markdown, drawn as a diagram, with a toggle to its source, a copy button and
 * a full size view. An unfinished block (`complete` false, e.g. a reply still being written) shows
 * as code until it's complete. A diagram Mermaid can't draw shows as code with a note.
 */
export function MermaidBlock({ source, complete = true }: { source: string; complete?: boolean }) {
  const [theme] = useTheme()
  const key = cacheKey(source, theme)
  // The last drawing, kept while the next one is drawn (after the theme or the source changed), so
  // the block doesn't fall back to code in between and an open lightbox stays open.
  const [last, setLast] = useState<{ source: string; result: Drawn } | null>(null)
  // A drawing found in the cache counts as the last one too (React's way of storing something
  // from an earlier render: a guarded update while rendering).
  const cached = complete ? drawn.get(key) : undefined
  if (cached && (last?.source !== source || last.result !== cached)) setLast({ source, result: cached })
  const hasDrawn = last !== null
  const [showSource, setShowSource] = useState(false)
  const [copied, setCopied] = useState(false)
  const [open, setOpen] = useState(false)
  const opener = useRef<HTMLButtonElement>(null)
  const refocus = useRef(false)

  useEffect(() => {
    if (!complete || drawn.has(key)) return
    let live = true
    // The first drawing isn't held back: only changes to a drawn block are debounced.
    const timer = window.setTimeout(
      () => {
        drawCached(source, theme).then((result) => live && setLast({ source, result }))
      },
      hasDrawn ? DEBOUNCE_MS : 0,
    )
    return () => {
      live = false
      window.clearTimeout(timer)
    }
  }, [complete, key, source, theme, hasDrawn])

  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(false), 1500)
    return () => window.clearTimeout(timer)
  }, [copied])

  // Back to the diagram once the lightbox is gone (while it's open, the page is inert).
  useEffect(() => {
    if (open || !refocus.current) return
    refocus.current = false
    opener.current?.focus()
  }, [open])

  const current = cached ?? (last && last.source === source ? last.result : null)
  // Until this source is drawn, the previous diagram stays (not a previous failure: its note).
  const previous = last && 'url' in last.result ? last.result : null
  const result = !complete ? null : (current ?? previous)
  const image = result && 'url' in result ? result : null
  const failed = result !== null && 'failed' in result
  const diagram = image !== null && !showSource

  const code = (
    <pre className="bx-code-block">
      <code className="language-mermaid">{source}</code>
    </pre>
  )
  if (!complete) return <div className="bx-mermaid">{code}</div>

  return (
    <div className="bx-mermaid">
      {/* Its buttons and the diagram are clicked on: a double click there isn't one on the text
          around (e.g. the kanban opens a description's editor on one). */}
      <div className="bx-mermaid-bar" onDoubleClick={stop}>
        <span className="bx-mermaid-label">Mermaid</span>
        {image && (
          <IconButton
            size="sm"
            variant="ghost"
            label={showSource ? 'Show diagram' : 'Show source'}
            icon={showSource ? <Workflow /> : <Code />}
            onClick={() => setShowSource((value) => !value)}
          />
        )}
        <IconButton
          size="sm"
          variant="ghost"
          label={copied ? 'Copied' : 'Copy source'}
          icon={copied ? <Check /> : <Copy />}
          onClick={() => {
            copyText(source).then((ok) => ok && setCopied(true))
          }}
        />
        {image && (
          <IconButton
            size="sm"
            variant="ghost"
            label="Open full size"
            icon={<Maximize2 />}
            onClick={() => setOpen(true)}
          />
        )}
      </div>
      {diagram ? (
        <div className="bx-mermaid-scroll" onDoubleClick={stop}>
          <button
            ref={opener}
            type="button"
            className="bx-mermaid-diagram"
            aria-label="Open diagram full size"
            onClick={() => setOpen(true)}
          >
            <img className="bx-mermaid-image" src={image.url} alt="Diagram" width={image.width} height={image.height} />
          </button>
        </div>
      ) : (
        code
      )}
      {failed && <p className="bx-mermaid-note">Couldn't render diagram</p>}
      {open && image && (
        <FullSizeDiagram
          image={image}
          onClose={() => {
            refocus.current = true
            setOpen(false)
          }}
        />
      )}
    </div>
  )
}
