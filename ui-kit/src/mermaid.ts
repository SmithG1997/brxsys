/**
 * Finding Mermaid diagrams in rendered Markdown: react-markdown hands its `pre` component the hast
 * node, whose `code` child carries the fence's language as a `language-<name>` class. Only the
 * shape used here is typed, so the kit doesn't depend on hast's types.
 */
type HastNode = {
  type?: string
  tagName?: string
  value?: string
  properties?: { className?: unknown }
  children?: HastNode[]
  position?: { start?: { offset?: number }; end?: { offset?: number } }
}

function textOf(node: HastNode): string {
  if (node.type === 'text') return node.value ?? ''
  return (node.children ?? []).map(textOf).join('')
}

/** The source of a ```mermaid block from react-markdown's `pre` node, or null for any other block. */
export function mermaidSource(pre: unknown): string | null {
  const node = pre as HastNode | null | undefined
  if (!node || node.tagName !== 'pre') return null
  const code = node.children?.find((child) => child.type === 'element')
  if (!code || code.tagName !== 'code') return null
  const classes = code.properties?.className
  if (!Array.isArray(classes) || !classes.includes('language-mermaid')) return null
  // The Markdown parser ends a block's text with a newline of its own.
  return textOf(code).replace(/\n$/, '')
}

/**
 * Whether the fenced block behind react-markdown's `pre` node has its closing fence in `markdown`,
 * the text it was rendered from. A fence that's still open runs to the end of the text, so a reply
 * that's still being written shows its last block as unfinished until the closing fence comes.
 */
export function fenceClosed(markdown: string, pre: unknown): boolean {
  const position = (pre as HastNode | null | undefined)?.position
  const start = position?.start?.offset
  const end = position?.end?.offset
  if (start === undefined || end === undefined) return false
  const lines = markdown.slice(start, end).split('\n')
  if (lines.length < 2) return false
  const open = /^(`{3,}|~{3,})/.exec(lines[0])
  // Inside a list or a quote the closing line keeps its indent or `>` markers.
  const close = /^[\s>]*(`{3,}|~{3,})\s*$/.exec(lines[lines.length - 1])
  if (!open || !close) return false
  return close[1][0] === open[1][0] && close[1].length >= open[1].length
}
