import { describe, expect, it, vi } from 'vitest'
import { FrameSync, frameMove, type FrameWindow } from './frameSync'

describe('frameMove', () => {
  it('does nothing when the frame is there already', () => {
    expect(frameMove('/pkg/agent/#12', '/pkg/agent/#12')).toEqual({ kind: 'none' })
  })

  it('sets only the fragment when only the fragment changes', () => {
    expect(frameMove('/pkg/agent/#12', '/pkg/agent/#15')).toEqual({
      kind: 'fragment',
      url: '/pkg/agent/#15',
    })
    expect(frameMove('/pkg/agent/?a=1', '/pkg/agent/?a=1#x')).toEqual({
      kind: 'fragment',
      url: '/pkg/agent/?a=1#x',
    })
  })

  it('keeps the page when the fragment is left off', () => {
    expect(frameMove('/pkg/agent/#12', '/pkg/agent/')).toEqual({
      kind: 'fragment',
      url: '/pkg/agent/#',
    })
  })

  it('loads another path or query', () => {
    expect(frameMove('/pkg/agent/#12', '/pkg/agent/settings#12')).toEqual({
      kind: 'load',
      url: '/pkg/agent/settings#12',
    })
    expect(frameMove('/pkg/kanban/?task=1', '/pkg/kanban/?task=2')).toEqual({
      kind: 'load',
      url: '/pkg/kanban/?task=2',
    })
    expect(frameMove('/pkg/kanban/', '/pkg/kanban/?task=2#c')).toEqual({
      kind: 'load',
      url: '/pkg/kanban/?task=2#c',
    })
  })

  it("loads when the frame's location can't be read", () => {
    expect(frameMove(null, '/pkg/agent/#1')).toEqual({ kind: 'load', url: '/pkg/agent/#1' })
  })
})

/**
 * A frame's window that navigates as a browser does: a fragment change stays in the document and
 * fires `hashchange`, anything else loads a new document. Both tell `onReport`, as PackageFrame's
 * history watching and load handling do.
 */
function fakeFrame(start: string, onReport: (url: string) => void) {
  let location = start
  const loads: string[] = []
  const fragments: string[] = []
  const frame: FrameWindow & { navigateItself: (url: string) => void } = {
    current: () => location,
    replace: vi.fn((url: string) => {
      const move = frameMove(location, url)
      // A bare `#` reads back as no fragment, as `location.hash` does.
      location = url.endsWith('#') ? url.slice(0, -1) : url
      if (move.kind === 'fragment') fragments.push(location)
      else loads.push(location)
      onReport(location)
    }),
    navigateItself: (url: string) => {
      location = url
      onReport(url)
    },
  }
  return { frame, loads, fragments }
}

describe('FrameSync', () => {
  /** A frame and a shell following each other, as PackagePage and PackageFrame do. */
  function setUp(start: string) {
    const sync = new FrameSync(start)
    const shell: string[] = []
    const { frame, loads, fragments } = fakeFrame(start, (url) => {
      const follow = sync.moved(url)
      if (follow !== null) {
        shell.push(follow)
        // The shell's route changes to it, which hands the frame its new `src`.
        sync.go(follow, frame)
      }
    })
    return { sync, frame, shell, loads, fragments }
  }

  it('changes only the fragment of an open page, without a loop', () => {
    const { sync, frame, shell, loads, fragments } = setUp('/pkg/agent/#3')
    expect(sync.go('/pkg/agent/#7', frame)).toEqual({ kind: 'fragment', url: '/pkg/agent/#7' })
    expect(fragments).toEqual(['/pkg/agent/#7'])
    expect(loads).toEqual([])
    // The frame's hashchange reports where the shell sent it: not handed back to the shell.
    expect(shell).toEqual([])
    expect(frame.replace).toHaveBeenCalledTimes(1)
  })

  it('loads another path, without a loop', () => {
    const { sync, frame, shell, loads } = setUp('/pkg/demo/')
    expect(sync.go('/pkg/demo/other?q=1', frame)).toEqual({
      kind: 'load',
      url: '/pkg/demo/other?q=1',
    })
    expect(loads).toEqual(['/pkg/demo/other?q=1'])
    expect(shell).toEqual([])
    expect(frame.replace).toHaveBeenCalledTimes(1)
  })

  it('hands on where the frame goes by itself, and only once', () => {
    const { sync, frame, shell } = setUp('/pkg/agent/#3')
    frame.navigateItself('/pkg/agent/#4')
    expect(shell).toEqual(['/pkg/agent/#4'])
    // The shell's route following it doesn't send the frame there again.
    expect(sync.go('/pkg/agent/#4', frame)).toEqual({ kind: 'none' })
    expect(frame.replace).not.toHaveBeenCalled()
  })

  it('goes back to a fragment the frame left by itself', () => {
    const { sync, frame, fragments } = setUp('/pkg/agent/#3')
    frame.navigateItself('/pkg/agent/#4')
    // A notification for the first one again.
    expect(sync.go('/pkg/agent/#3', frame)).toEqual({ kind: 'fragment', url: '/pkg/agent/#3' })
    expect(fragments).toEqual(['/pkg/agent/#3'])
  })

  it("does nothing for the src it has, and doesn't report what it can't read", () => {
    const { sync, frame } = setUp('/pkg/agent/')
    expect(sync.go('/pkg/agent/', frame)).toEqual({ kind: 'none' })
    expect(sync.moved(null)).toBeNull()
    expect(sync.moved('/pkg/agent/')).toBeNull()
  })

  it('sends a frame without a readable location to the whole URL', () => {
    const sync = new FrameSync('/pkg/agent/')
    const replace = vi.fn()
    expect(sync.go('/pkg/agent/#2', { current: () => null, replace })).toEqual({
      kind: 'load',
      url: '/pkg/agent/#2',
    })
    expect(replace).toHaveBeenCalledWith('/pkg/agent/#2')
    expect(sync.moved('/pkg/agent/#2')).toBeNull()
  })
})
