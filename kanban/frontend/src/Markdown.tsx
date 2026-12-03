import { MermaidBlock, mermaidSource } from '@brxsys/ui-kit'
import { Paperclip } from '@brxsys/ui-kit/icons'
import { useEffect, useState, type ComponentProps } from 'react'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { attachmentBlob, attachmentId } from './api'

/**
 * An attached image. Attachments need the user's token, which an <img> can't send, so it's
 * fetched and shown from a blob URL.
 */
function Image({ src, alt }: { src?: string; alt?: string }) {
  const id = attachmentId(src)
  const [url, setUrl] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    if (id === null) return
    let live = true
    attachmentBlob(id).then(
      (blob) => live && setUrl(blob),
      () => live && setFailed(true),
    )
    return () => {
      live = false
    }
  }, [id])
  // Only attachments: other images would load from anywhere, and tell whoever serves them that
  // someone read the task.
  if (id === null) return <span className="md-missing">{alt || 'image'}</span>
  if (failed) return <span className="md-missing">{alt || 'image'} (couldn't load)</span>
  return url ? <img src={url} alt={alt ?? ''} /> : <span className="md-loading" aria-label="Loading image" />
}

/** A link: attachments open from a blob URL (they need the token); others in a new tab. */
function Link({ href, children }: ComponentProps<'a'>) {
  const id = attachmentId(href)
  if (id === null) {
    return (
      <a href={href} target="_blank" rel="noreferrer">
        {children}
      </a>
    )
  }
  return (
    <a
      href={href}
      className="md-file"
      onClick={(event) => {
        event.preventDefault()
        // Opened before the fetch, so it counts as the click's popup.
        const tab = window.open('', '_blank')
        attachmentBlob(id).then(
          (url) => (tab ? (tab.location.href = url) : window.open(url, '_blank')),
          () => tab?.close(),
        )
      }}
    >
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

/** Markdown with GitHub's extensions (tables, task lists, strikethrough). */
export function Markdown({ text }: { text: string }) {
  return (
    <div className="kb-markdown">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  )
}
