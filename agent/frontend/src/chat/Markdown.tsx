import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'

/** Raw HTML in the text isn't rendered (react-markdown's default), so a reply can't inject markup. */
const components: Components = {
  // The page is in the shell's iframe: links open next to it rather than inside.
  a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noreferrer" />,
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
