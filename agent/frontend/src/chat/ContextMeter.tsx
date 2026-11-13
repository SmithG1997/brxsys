import { Meter, cx, type Tone } from '@brxsys/ui-kit'
import type { ContextSize } from '../api'

/** From here on the meter warns that the context is getting full. */
const WARN = 0.75
const FULL = 0.9

/** How full the session's context is, for the composer: a meter and the share used, or just the
 * count when the model's window isn't known. Nothing until a reply has said. */
export function ContextMeter({ context }: { context: ContextSize | null }) {
  if (context?.used == null) return null
  const { used, window } = context
  if (!window) {
    const title = `Context: ${tokens(used)} tokens`
    return (
      <span className="chat-context" title={title} role="status" aria-label={title}>
        {short(used)}
      </span>
    )
  }
  const share = used / window
  const percent = Math.round(share * 100)
  // A provider's absurd count mustn't squeeze the composer.
  const label = percent > 999 ? '>999%' : `${percent}%`
  const tone: Tone = share >= FULL ? 'rose' : share >= WARN ? 'peach' : 'accent'
  const title = `Context: ${tokens(used)} of ${tokens(window)} tokens (${percent}%)`
  return (
    <span className={cx('chat-context', share >= WARN && 'chat-context--full')} title={title}>
      <Meter className="chat-context-meter" value={share} tone={tone} label={title} />
      <span aria-hidden>{label}</span>
    </span>
  )
}

const tokens = (n: number) => n.toLocaleString('en-US')

/** A count for the composer: 950, 12.3k, 1.2M, capped at >999M. */
function short(n: number) {
  if (n < 1000) return `${n}`
  if (n < 1_000_000) return `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)}k`
  if (n < 999_950_000) return `${(n / 1_000_000).toFixed(n < 10_000_000 ? 1 : 0)}M`
  return '>999M'
}
