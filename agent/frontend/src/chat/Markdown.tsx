import { IconButton, MermaidBlock, fenceClosed, mermaidSource, useToast } from '@brxsys/ui-kit'
import { Download, ImageOff, X } from '@brxsys/ui-kit/icons'
import { createContext, useContext, useEffect, useRef, useState, type ComponentProps } from 'react'
import { createPortal } from 'react-dom'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { downloadFile, fileBlob, fileId, loadedFile, markUndecodable, undecodable } from './files'

/** What Tab can reach in the lightbox. */
const FOCUSABLE = 'button:not(:disabled), [href], [tabindex]:not([tabindex="-1"])'

/** The image full size over the page. Built on <dialog>: Escape, a backdrop click or the close
 * button closes it. In a portal, since the image sits inside a paragraph. Tab stays on its
 * controls: in the package's iframe, the browser would otherwise move focus out to the shell. */
function Lightbox({ src, alt, onClose }: { src: string; alt: string; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const dialog = ref.current
    if (dialog && !dialog.open) dialog.showModal()
  }, [])
  return createPortal(
    <dialog
      ref={ref}
      className="chat-lightbox"
      aria-label={alt || 'Image'}
      onCancel={(event) => {
        event.preventDefault()
        onClose()
      }}
      // The browser may close it without a cancel event (e.g. a second Escape in a row): follow it.
      onClose={onClose}
      onClick={(event) => {
        // React events bubble through the portal to the image's React parents: for an image inside
        // a file link, a click here would also download the file.
        event.stopPropagation()
        // Anywhere but the image itself (the backdrop, the space around it) closes it.
        if (!(event.target instanceof HTMLImageElement)) onClose()
      }}
      onAuxClick={(event) => event.stopPropagation()}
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
      <img className="chat-lightbox-image" src={src} alt={alt} />
      <IconButton className="chat-lightbox-close" label="Close" icon={<X />} onClick={onClose} />
    </dialog>,
    document.body,
  )
}

/**
 * An image from the system's file store, fetched with the user's token and shown from a blob URL.
 * Clicking it opens it full size. `size`, when known (a tool result's image), shapes the loading
 * box like the image, so it doesn't jump when the image comes.
 */
export function FileImage({ id, alt, size }: { id: string; alt: string; size?: { width: number; height: number } }) {
  // Keyed by id where it's used, so a changed src starts over rather than showing the old image.
  // A file fetched already shows at once, without a frame of the loading placeholder.
  // A file whose bytes didn't decode before shows as unavailable at once, not as a broken image.
  const [state, setState] = useState<{ url: string | null; failed: boolean }>(() =>
    undecodable(id) ? { url: null, failed: true } : { url: loadedFile(id)?.url ?? null, failed: false },
  )
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  const refocus = useRef(false)
  // Back to the image once the lightbox is gone (while the modal dialog is open, the page is inert).
  useEffect(() => {
    if (open || !refocus.current) return
    refocus.current = false
    button.current?.focus()
  }, [open])
  useEffect(() => {
    // Always awaited, even when the first render found nothing: another copy of the image may
    // have finished the fetch since then (the cached promise then resolves at once). A failure
    // already shown (bytes that aren't an image) stays.
    let live = true
    fileBlob(id).then(
      (file) => live && setState((prev) => (prev.failed || prev.url === file.url ? prev : { url: file.url, failed: false })),
      () => live && setState({ url: null, failed: true }),
    )
    return () => {
      live = false
    }
  }, [id])
  const { url, failed } = state
  if (failed) {
    return (
      <span className="chat-image-missing" role="img" aria-label={alt ? `Image unavailable: ${alt}` : 'Image unavailable'}>
        <ImageOff aria-hidden />
        <span>
          Image unavailable
          {alt && <span className="chat-image-missing-alt">{alt}</span>}
        </span>
      </span>
    )
  }
  if (!url) {
    return (
      <span
        className="chat-image-loading"
        role="img"
        aria-label={alt ? `Loading image: ${alt}` : 'Loading image'}
        style={size && size.width > 0 && size.height > 0 ? { aspectRatio: `${size.width} / ${size.height}` } : undefined}
      />
    )
  }
  return (
    <>
      <button
        ref={button}
        type="button"
        className="chat-image"
        aria-label={alt ? `Open image: ${alt}` : 'Open image'}
        onClick={(event) => {
          // An image inside a link opens here, not the link too.
          event.preventDefault()
          event.stopPropagation()
          setOpen(true)
        }}
      >
        {/* Bytes that aren't an image (e.g. a PDF) fail here, after the fetch worked. */}
        <img
          src={url}
          alt={alt}
          onError={() => {
            markUndecodable(id)
            setState({ url: null, failed: true })
          }}
        />
      </button>
      {open && (
        <Lightbox
          src={url}
          alt={alt}
          onClose={() => {
            refocus.current = true
            setOpen(false)
          }}
        />
      )}
    </>
  )
}

/** An image: file store ones are fetched with the token; others as react-markdown shows them. */
function Image({ node: _node, src, alt, ...props }: ComponentProps<'img'> & { node?: unknown }) {
  const id = fileId(typeof src === 'string' ? src : null)
  if (id === null) return <img src={src} alt={alt} {...props} />
  return <FileImage key={id} id={id} alt={alt ?? ''} />
}

/** A link: file store ones download the file with the token (the bare URL would be refused);
 * others open next to the page, since it's in the shell's iframe. */
function Link({ node: _node, href, children, ...props }: ComponentProps<'a'> & { node?: unknown }) {
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const id = fileId(href)
  const download = (text: string) => {
    if (busy || id === null) return
    setBusy(true)
    downloadFile(id, text)
      .catch((err: unknown) =>
        toast({
          tone: 'rose',
          message: `Couldn't download ${text.trim() || 'the file'}: ${err instanceof Error ? err.message : String(err)}`,
        }),
      )
      .finally(() => setBusy(false))
  }
  if (id === null) {
    return (
      <a href={href} {...props} target="_blank" rel="noreferrer">
        {children}
      </a>
    )
  }
  return (
    <a
      href={href}
      {...props}
      className="chat-file-link"
      aria-busy={busy || undefined}
      onClick={(event) => {
        event.preventDefault()
        download(event.currentTarget.textContent ?? '')
      }}
      // A middle click would open the bare URL in a new tab, which the system refuses: download.
      onAuxClick={(event) => {
        if (event.button !== 1) return
        event.preventDefault()
        download(event.currentTarget.textContent ?? '')
      }}
    >
      <Download aria-hidden />
      {children}
    </a>
  )
}

/** The text being rendered, for the code blocks: whether a reply still being written has closed
 * a block's fence. In a context, so the components stay the same and nothing remounts per word. */
const Source = createContext<{ text: string; writing: boolean }>({ text: '', writing: false })

/** A code block; a ```mermaid one is drawn as a diagram once it's complete. */
function Pre({ node, ...props }: ComponentProps<'pre'> & { node?: unknown }) {
  const { text, writing } = useContext(Source)
  const source = mermaidSource(node)
  if (source !== null) return <MermaidBlock source={source} complete={!writing || fenceClosed(text, node)} />
  return <pre {...props} className="bx-code-block" />
}

/** Raw HTML in the text isn't rendered (react-markdown's default), so a reply can't inject markup.
 * react-markdown's default `urlTransform` keeps `/api/files/<id>` and same-origin URLs as they are. */
const components: Components = {
  a: Link,
  img: Image,
  pre: Pre,
}

/** A reply's text, as Markdown with GitHub's extensions (tables, task lists, strikethrough).
 * `writing`: the reply is still coming, so its last code block may be unfinished. */
export function Markdown({ text, writing = false }: { text: string; writing?: boolean }) {
  return (
    <div className="chat-markdown">
      <Source.Provider value={{ text, writing }}>
        <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
          {text}
        </ReactMarkdown>
      </Source.Provider>
    </div>
  )
}
