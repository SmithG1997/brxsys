import { IconButton, useToast } from '@brxsys/ui-kit'
import { Download, ImageOff, X } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type ComponentProps } from 'react'
import { createPortal } from 'react-dom'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { downloadFile, fileBlob, fileId } from './files'

/** The image full size over the page. Built on <dialog>: Escape, a backdrop click or the close
 * button closes it. In a portal, since the image sits inside a paragraph. */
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
        // Anywhere but the image itself (the backdrop, the space around it) closes it.
        if (!(event.target instanceof HTMLImageElement)) onClose()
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
 * Clicking it opens it full size.
 */
function FileImage({ id, alt }: { id: string; alt: string }) {
  // Keyed by id where it's used, so a changed src starts over rather than showing the old image.
  const [state, setState] = useState<{ url: string | null; failed: boolean }>({ url: null, failed: false })
  const [open, setOpen] = useState(false)
  useEffect(() => {
    let live = true
    fileBlob(id).then(
      (file) => live && setState({ url: file.url, failed: false }),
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
  if (!url) return <span className="chat-image-loading" role="img" aria-label={alt ? `Loading image: ${alt}` : 'Loading image'} />
  return (
    <>
      <button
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
        <img src={url} alt={alt} />
      </button>
      {open && <Lightbox src={url} alt={alt} onClose={() => setOpen(false)} />}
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
        if (busy) return
        const text = event.currentTarget.textContent ?? ''
        setBusy(true)
        downloadFile(id, text)
          .catch((err: unknown) =>
            toast({
              tone: 'rose',
              message: `Couldn't download ${text.trim() || 'the file'}: ${err instanceof Error ? err.message : String(err)}`,
            }),
          )
          .finally(() => setBusy(false))
      }}
    >
      <Download aria-hidden />
      {children}
    </a>
  )
}

/** Raw HTML in the text isn't rendered (react-markdown's default), so a reply can't inject markup.
 * react-markdown's default `urlTransform` keeps `/api/files/<id>` and same-origin URLs as they are. */
const components: Components = {
  a: Link,
  img: Image,
  pre: ({ node: _node, ...props }) => <pre {...props} className="bx-code-block" />,
}

/** A reply's text, as Markdown with GitHub's extensions (tables, task lists, strikethrough). */
export function Markdown({ text }: { text: string }) {
  return (
    <div className="chat-markdown">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  )
}
