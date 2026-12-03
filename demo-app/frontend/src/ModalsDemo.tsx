import type { OpenModalOptions } from '@brxsys/client'
import { Button, Card, CardHeader, Container, Field, Input, PageHeader } from '@brxsys/ui-kit'
import { useState } from 'react'
import { appUrl, open, type Outcome } from './modals'

const SIZES = ['small', 'medium', 'large', 'full'] as const

/** Shows how the last modal ended. */
export function OutcomeLine({ outcome }: { outcome: Outcome | null }) {
  if (!outcome) return null
  return (
    <p className="demo-outcome" role="status">
      {outcome.kind === 'result' && <>Result: {JSON.stringify(outcome.result)}</>}
      {outcome.kind === 'dismissed' && <>Dismissed</>}
      {outcome.kind === 'error' && <>Error: {outcome.error}</>}
    </p>
  )
}

/**
 * Trying out the shell's modals: opens this app's modal page (`./modal`) in each size, with data,
 * and shows what it returns. Also asks for URLs the shell must refuse.
 */
export function ModalsDemo() {
  const [message, setMessage] = useState('Hello from the opener')
  const [outcome, setOutcome] = useState<Outcome | null>(null)

  const run = async (url: string, options?: OpenModalOptions) => {
    setOutcome(null)
    setOutcome(await open(url, options))
  }

  return (
    <Container className="page">
      <PageHeader title="Modals" description="Pages of packages, opened by the shell in a modal." />
      <div className="demo-stack">
        <Card>
          <CardHeader title="Open the modal page" description="It gets the message below as its data." />
          <div className="demo-stack">
            <Field label="Message">
              <Input value={message} onChange={(event) => setMessage(event.target.value)} />
            </Field>
            <div className="demo-row">
              {SIZES.map((size) => (
                <Button key={size} onClick={() => void run(appUrl('modal'), { size, data: { message, depth: 1 } })}>
                  Open {size}
                </Button>
              ))}
            </div>
          </div>
        </Card>
        <Card>
          <CardHeader title="Refused" description="The shell only opens package pages of this system." />
          <div className="demo-row">
            <Button variant="soft" onClick={() => void run('https://example.com')}>
              Open https://example.com
            </Button>
            <Button variant="soft" onClick={() => void run('/api/files/x')}>
              Open /api/files/x
            </Button>
          </div>
        </Card>
        <OutcomeLine outcome={outcome} />
      </div>
    </Container>
  )
}
