import type { ToolResultBlock, ToolUseBlock } from '../api'

/** Where a call is: it waits for the user's approval, runs now, waits its turn behind the calls
 * before it, has a result, or won't run (its run ended without one). */
export type CallState = 'waiting' | 'running' | 'queued' | 'finished' | 'not-run'

/** Where the call is: `running` says the run goes on, `current` is the call that runs now. */
export function callState(
  block: ToolUseBlock,
  results: Map<string, ToolResultBlock>,
  running: boolean,
  current: string | null,
  approval: { id: string } | null,
): CallState {
  if (approval?.id === block.id) return 'waiting'
  if (results.has(block.id)) return 'finished'
  if (!running) return 'not-run'
  return current === block.id ? 'running' : 'queued'
}

/** The input in a line: what it's most about (a command, a path), else its text values. */
export function summary(input: Record<string, unknown>): string {
  const vm = typeof input.vm === 'string' ? `${input.vm}: ` : ''
  const name = typeof input.name === 'string' ? input.name.trim() : ''
  for (const key of ['command', 'path', 'text']) {
    const value = input[key]
    if (typeof value === 'string' && value.trim()) {
      return vm + (name ? `${name}: ` : '') + value.trim().split('\n', 1)[0]
    }
  }
  if (name) return vm + name
  return Object.entries(input)
    .filter(([key]) => key !== 'approval')
    .map(([, value]) => value)
    .filter((value): value is string => typeof value === 'string' && value.trim() !== '')
    .join(' · ')
}

/** Which call the row shows: the one that waits for approval, else the one that runs, else the
 * last one that ran (between calls, none runs), else the first. */
export function visibleCall(states: CallState[]): number {
  const waiting = states.indexOf('waiting')
  if (waiting >= 0) return waiting
  const running = states.indexOf('running')
  if (running >= 0) return running
  const finished = states.lastIndexOf('finished')
  return finished >= 0 ? finished : 0
}
