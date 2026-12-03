import { Button, EmptyState } from '@brxsys/ui-kit'
import { FileWarning, RotateCw } from '@brxsys/ui-kit/icons'

/** Shown while a file loads. */
export function Loading() {
  return (
    <div className="fv-center" role="status">
      <span className="bx-spinner" aria-hidden />
      <span className="fv-muted">Loading…</span>
    </div>
  )
}

/** A file that couldn't be shown, with Retry when trying again may help. */
export function Problem({ title, description, onRetry }: { title: string; description?: string; onRetry?: () => void }) {
  return (
    <div className="fv-center">
      <EmptyState
        icon={<FileWarning />}
        title={title}
        description={description}
        action={
          onRetry && (
            <Button icon={<RotateCw />} onClick={onRetry}>
              Retry
            </Button>
          )
        }
      />
    </div>
  )
}

/** The usual failure of loading a file. */
export function LoadFailed({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const detail = error instanceof Error ? error.message : String(error)
  return <Problem title="Couldn't load the file" description={detail} onRetry={onRetry} />
}
