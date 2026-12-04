import { MermaidBlock, mermaidSource } from '@brxsys/ui-kit'
import { Paperclip } from '@brxsys/ui-kit/icons'
import { useContext, useEffect, useState, type ComponentProps } from 'react'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { attachmentBlob, attachmentId, type Attachment } from './api'
import { openAttachment, TaskFiles } from './preview'

/** Opens an attachment in the file viewer, with the task's files around it. */
function useOpen(id: number | null, name: string | undefined) {
  const files = useContext(TaskFiles)
  return (event: { preventDefault: () => void }) => {
    event.preventDefault()
    if (id !== null) openAttachment(files, id, name).catch((err) => console.error('couldn’t open the file', err))
  }
}

/**
 * An attached image; a click opens it in the file viewer. Attachments need the user's token,
 * which an <img> can't send, so it's fetched and shown from a blob URL. One the task says isn't
 * an image (e.g. a video linked as one) is shown as a link, so it's never fetched whole.
 */
function Image({ src, alt }: { src?: string; alt?: string }) {
  const id = attachmentId(src)
  const known = useContext(TaskFiles).find((file) => file.id === id)
  const image = !known || known.content_type.startsWith('image/')
  const [url, setUrl] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  const open = useOpen(id, known?.filename ?? alt)
  useEffect(() => {
    if (id === null || !image) return
    let live = true
    attachmentBlob(id).then(
      (blob) => live && setUrl(blob),
      () => live && setFailed(true),
    )
    return () => {
      live = false
    }
  }, [id, image])
  // Only attachments: other images would load from anywhere, and tell whoever serves them that
  // someone read the task.
  if (id === null) return <span className="md-missing">{alt || 'image'}</span>
  if (!image) return <Link href={src}>{alt || known?.filename}</Link>
  if (failed) return <span className="md-missing">{alt || 'image'} (couldn't load)</span>
  return url ? (
    <button type="button" className="md-image-open" title={`Open ${alt || 'image'}`} onClick={open}>
      <img src={url} alt={alt ?? ''} />
    </button>
  ) : (
    <span className="md-loading" aria-label="Loading image" />
  )
}

/** A link: attachments open in the file viewer (they need the token); others in a new tab. */
function Link({ href, children }: ComponentProps<'a'>) {
  const id = attachmentId(href)
  const open = useOpen(id, typeof children === 'string' ? children : undefined)
  if (id === null) {
    return (
      <a href={href} target="_blank" rel="noreferrer">
        {children}
      </a>
    )
  }
  return (
    <a href={href} className="md-file" onClick={open}>
      <Paperclip aria-hidden />
      {children}
    </a>
  )
}

/** Raw HTML in the text isn't rendered (react-markdown's default), so a task can't inject markup. */
const components: Components = {
  a: ({ node: _node, ...props }) => <Link {...props} />,
  img: ({ node: _node, src, alt }) => <Image src={typeof src === 'string' ? src : undefined} alt={alt} />,
  // A ```mermaid block is drawn as a diagram.
  pre: ({ node, ...props }) => {
    const source = mermaidSource(node)
    if (source !== null) return <MermaidBlock source={source} />
    return <pre {...props} className="bx-code-block" />
  },
}

/**
 * Markdown with GitHub's extensions (tables, task lists, strikethrough). Its attachments open in
 * the file viewer with `files`, the task's, to go through.
 */
export function Markdown({ text, files = NO_FILES }: { text: string; files?: Attachment[] }) {
  return (
    <TaskFiles.Provider value={files}>
      <div className="kb-markdown">
        <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
          {text}
        </ReactMarkdown>
      </div>
    </TaskFiles.Provider>
  )
}

const NO_FILES: Attachment[] = []
