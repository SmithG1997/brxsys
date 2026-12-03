import { Check, Code, Copy, Maximize2, Workflow, X } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { copyText } from '../clipboard'
import { useTheme, type Theme } from '../theme'
import { IconButton } from './Button'

/** What Tab can reach in the lightbox. */
const FOCUSABLE = 'button:not(:disabled), [href], [tabindex]:not([tabindex="-1"])'

/**
 * Content full size over the page. Built on <dialog>: Escape, a click anywhere but the content or
 * the close button closes it. In a portal, since it's opened from inside text. Tab stays on its
 * controls: in a package's iframe, the browser would otherwise move focus out to the shell.
 */
export function Lightbox({ label, onClose, children }: { label: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const dialog = ref.current
    if (dialog && !dialog.open) dialog.showModal()
  }, [])
  return createPortal(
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
        // React events bubble through the portal to the opener's React parents.
        event.stopPropagation()
        if (!(event.target as Element).closest('.bx-lightbox-content')) onClose()
      }}
      onKeyDown={(event) => {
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
      <IconButton className="bx-lightbox-close" label="Close" icon={<X />} onClick={onClose} />
    </dialog>,
    document.body,
  )
}

/** A drawn diagram, as an SVG image of its own size; or a diagram Mermaid couldn't draw. */
type Drawn = { url: string; width: number; height: number } | { failed: true }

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
  // The last drawing, kept while the next one is drawn (e.g. after the theme changed).
  const [last, setLast] = useState<{ key: string; source: string; result: Drawn } | null>(null)
  const [showSource, setShowSource] = useState(false)
  const [copied, setCopied] = useState(false)
  const [open, setOpen] = useState(false)
  const opener = useRef<HTMLButtonElement>(null)
  const refocus = useRef(false)

  useEffect(() => {
    if (!complete || drawn.has(key)) return
    let live = true
    const timer = window.setTimeout(() => {
      drawCached(source, theme).then((result) => live && setLast({ key, source, result }))
    }, DEBOUNCE_MS)
    return () => {
      live = false
      window.clearTimeout(timer)
    }
  }, [complete, key, source, theme])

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

  const cached = drawn.get(key)
  const result = !complete ? null : (cached ?? (last && last.source === source ? last.result : null))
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
      <div className="bx-mermaid-bar">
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
        <div className="bx-mermaid-scroll">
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
        <Lightbox
          label="Diagram"
          onClose={() => {
            refocus.current = true
            setOpen(false)
          }}
        >
          <img className="bx-lightbox-image" src={image.url} alt="Diagram" />
        </Lightbox>
      )}
    </div>
  )
}
