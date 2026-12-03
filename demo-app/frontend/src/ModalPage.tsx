import { getModal, type ModalContext } from '@brxsys/client'
import { Button, DescriptionList, EmptyState, Field, Input } from '@brxsys/ui-kit'
import { useEffect, useRef, useState } from 'react'
import { appUrl, open, type Outcome } from './modals'
import { OutcomeLine } from './ModalsDemo'

/**
 * The page the modals demo opens in a shell modal: shows what it was opened with, and closes with a
 * result, resizes, or opens another modal on top of itself.
 */
export function ModalPage() {
  const modal = getModal()
  const [context, setContext] = useState<ModalContext | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState('Done')
  const [tall, setTall] = useState(false)
  const [outcome, setOutcome] = useState<Outcome | null>(null)
  const content = useRef<HTMLDivElement>(null)
  const depth = depthOf(context?.data)

  useEffect(() => {
    modal?.context().then(setContext, (err: unknown) => setError(err instanceof Error ? err.message : String(err)))
  }, [modal])

  useEffect(() => {
    if (context) modal?.setTitle(`Demo modal ${depth}`)
  }, [context, depth, modal])

  // The modal grows to the content (small and medium sizes).
  useEffect(() => {
    const element = content.current
    if (!modal || !element) return
    const observer = new ResizeObserver(() => modal.resize(element.offsetHeight))
    observer.observe(element)
    return () => observer.disconnect()
  }, [modal])

  if (!modal) {
    return (
      <div className="modal-page">
        <EmptyState title="Not in a modal" description="Open this page from the Modals demo page." />
      </div>
    )
  }

  return (
    <div ref={content} className="modal-page">
      <h2 className="modal-page-title">Demo modal {context ? depth : ''}</h2>
      {error && <p role="alert">{error}</p>}
      <DescriptionList
        items={[
          { label: 'Opener', value: <span data-testid="opener">{context?.opener ?? '…'}</span> },
          {
            label: 'Data',
            value: <code data-testid="data">{context ? JSON.stringify(context.data) : '…'}</code>,
          },
        ]}
      />
      <Field label="Result">
        <Input value={result} onChange={(event) => setResult(event.target.value)} />
      </Field>
      <div className="demo-row">
        <Button variant="primary" onClick={() => modal.close({ text: result, depth })}>
          Close with result
        </Button>
        <Button onClick={() => modal.close()}>Close</Button>
        <Button onClick={() => setTall((value) => !value)}>Resize</Button>
        <Button
          onClick={() => {
            setOutcome(null)
            void open(appUrl('modal'), { size: 'small', data: { message: 'Stacked', depth: depth + 1 } }).then(
              setOutcome,
            )
          }}
        >
          Open another modal
        </Button>
      </div>
      {tall && <div className="modal-page-filler" data-testid="filler" />}
      <OutcomeLine outcome={outcome} />
    </div>
  )
}

/** How deep in the stack the modal is, from its data. */
function depthOf(data: unknown): number {
  const depth = (data as { depth?: unknown } | null)?.depth
  return typeof depth === 'number' ? depth : 1
}
