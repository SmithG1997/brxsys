import { describe, expect, it } from 'vitest'
import { fenceClosed, mermaidSource } from './mermaid'

/** A `pre` node as react-markdown hands it over, for a block at `start..end` of the text. */
function pre(language: string | null, value: string, start = 0, end = 0) {
  return {
    type: 'element',
    tagName: 'pre',
    properties: {},
    position: { start: { offset: start }, end: { offset: end } },
    children: [
      {
        type: 'element',
        tagName: 'code',
        properties: language ? { className: [`language-${language}`] } : {},
        children: [{ type: 'text', value }],
      },
    ],
  }
}

/** The `pre` node of the first fenced block in `text`: up to its closing fence, or to the end. */
function block(text: string) {
  const start = text.indexOf('```')
  const close = text.indexOf('\n```', start + 3)
  return pre('mermaid', '', start, close === -1 ? text.length : close + 4)
}

describe('mermaidSource', () => {
  it('takes the source of a mermaid block without its last newline', () => {
    expect(mermaidSource(pre('mermaid', 'graph TD\n  A --> B\n'))).toBe('graph TD\n  A --> B')
  })

  it('leaves other blocks alone', () => {
    expect(mermaidSource(pre('js', 'let a\n'))).toBeNull()
    expect(mermaidSource(pre(null, 'graph TD\n'))).toBeNull()
    expect(mermaidSource({ type: 'element', tagName: 'p', children: [] })).toBeNull()
    expect(mermaidSource(undefined)).toBeNull()
  })
})

describe('fenceClosed', () => {
  it('sees the closing fence', () => {
    const text = 'Here:\n\n```mermaid\ngraph TD\n  A --> B\n```\n\nDone.'
    expect(fenceClosed(text, block(text))).toBe(true)
  })

  it('sees a block that runs to the end of the text as still open', () => {
    const text = 'Here:\n\n```mermaid\ngraph TD\n  A --> B'
    expect(fenceClosed(text, block(text))).toBe(false)
  })

  it('takes a closing fence at the very end', () => {
    const text = '```mermaid\ngraph TD\n```'
    expect(fenceClosed(text, pre('mermaid', '', 0, text.length))).toBe(true)
  })

  it("doesn't take a partial or different fence for the closing one", () => {
    const partial = '```mermaid\ngraph TD\n``'
    expect(fenceClosed(partial, pre('mermaid', '', 0, partial.length))).toBe(false)
    const tildes = '```mermaid\ngraph TD\n~~~'
    expect(fenceClosed(tildes, pre('mermaid', '', 0, tildes.length))).toBe(false)
    const shorter = '````mermaid\ngraph TD\n```'
    expect(fenceClosed(shorter, pre('mermaid', '', 0, shorter.length))).toBe(false)
  })

  it('takes a fence with only the opening line as open', () => {
    const text = '```mermaid'
    expect(fenceClosed(text, pre('mermaid', '', 0, text.length))).toBe(false)
  })

  it('takes closing fences in quotes and lists', () => {
    const quoted = '> ```mermaid\n> graph TD\n> ```'
    expect(fenceClosed(quoted, pre('mermaid', '', 2, quoted.length))).toBe(true)
    const listed = '- a\n\n  ```mermaid\n  graph TD\n  ```'
    expect(fenceClosed(listed, pre('mermaid', '', listed.indexOf('```'), listed.length))).toBe(true)
  })

  it('needs a position', () => {
    expect(fenceClosed('```mermaid\na\n```', { tagName: 'pre' })).toBe(false)
  })
})
