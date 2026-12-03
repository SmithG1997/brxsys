import { describe, expect, it } from 'vitest'
import { MODAL_DATA_MAX_BYTES } from '@brxsys/client'
import { checkJson, checkModalMessage, checkModalUrl } from './messages'

const ORIGIN = 'https://brx.example'

const open = (fields: Record<string, unknown>) =>
  checkModalMessage({ type: 'brxsys:modal-open', id: 'm1', url: '/pkg/demo_app/modal', ...fields }, ORIGIN)

describe('checkModalUrl', () => {
  it('takes package URLs on this origin', () => {
    expect(checkModalUrl('/pkg/demo_app/modal?x=1#y', ORIGIN)).toEqual({
      pkg: 'demo_app',
      url: '/pkg/demo_app/modal?x=1#y',
    })
    expect(checkModalUrl(`${ORIGIN}/pkg/file-viewer/view`, ORIGIN)).toEqual({
      pkg: 'file-viewer',
      url: '/pkg/file-viewer/view',
    })
    expect(checkModalUrl('/pkg/demo_app', ORIGIN)).toEqual({ pkg: 'demo_app', url: '/pkg/demo_app/' })
    expect(checkModalUrl('/pkg/demo_app?a=1', ORIGIN)).toEqual({ pkg: 'demo_app', url: '/pkg/demo_app/?a=1' })
  })

  it.each([
    'https://example.com',
    'https://example.com/pkg/demo_app/',
    '//example.com/pkg/demo_app/',
    '/\\example.com/pkg/demo_app/',
    'http://brx.example/pkg/demo_app/',
    '/api/files/x',
    '/pkg/',
    '/pkg',
    '/pkgs/demo_app/',
    '/pkg/demo_app/../../api/files/x',
    '/pkg/demo_app/%2e%2e/%2e%2e/api/files/x',
    '/pkg/%2e%2e/api/files/x',
    '/settings',
    'javascript:alert(1)',
    'data:text/html,hi',
    'about:blank',
    '',
    42,
    null,
    undefined,
  ])('refuses %s', (url) => {
    expect(checkModalUrl(url, ORIGIN)).toHaveProperty('error')
  })
})

describe('checkJson', () => {
  it('copies JSON', () => {
    const data = { files: [{ id: 'a', name: 'x.png' }], n: 1 }
    const checked = checkJson(data, 'data')
    expect(checked).toEqual({ value: data })
    expect((checked as { value: unknown }).value).not.toBe(data)
    expect(checkJson(undefined, 'data')).toEqual({ value: undefined })
    expect(checkJson(null, 'data')).toEqual({ value: null })
  })

  it('refuses data over 1 MB as JSON', () => {
    // The quotes take the string over the limit.
    const big = 'a'.repeat(MODAL_DATA_MAX_BYTES - 1)
    expect(checkJson(big, 'data')).toHaveProperty('error')
    expect(checkJson('a'.repeat(MODAL_DATA_MAX_BYTES - 2), 'data')).not.toHaveProperty('error')
    // Counted in UTF-8 bytes, not characters.
    expect(checkJson('é'.repeat(MODAL_DATA_MAX_BYTES / 2), 'data')).toHaveProperty('error')
  })

  it('refuses what JSON has no form for', () => {
    const cyclic: Record<string, unknown> = {}
    cyclic.self = cyclic
    expect(checkJson(cyclic, 'data')).toHaveProperty('error')
    expect(checkJson(10n, 'data')).toHaveProperty('error')
    expect(checkJson(() => {}, 'data')).toHaveProperty('error')
  })
})

describe('checkModalMessage', () => {
  it('reads an open request', () => {
    expect(open({ size: 'full', data: { a: [1, 2] } })).toEqual({
      ok: true,
      message: { kind: 'open', id: 'm1', pkg: 'demo_app', url: '/pkg/demo_app/modal', size: 'full', data: { a: [1, 2] } },
    })
  })

  it('opens medium by default', () => {
    expect(open({})).toMatchObject({ ok: true, message: { size: 'medium', data: undefined } })
  })

  it('refuses a bad open request with its id', () => {
    expect(open({ url: 'https://example.com' })).toMatchObject({ ok: false, id: 'm1' })
    expect(open({ url: '/api/files/x' })).toMatchObject({ ok: false, id: 'm1' })
    expect(open({ url: 'javascript:alert(1)' })).toMatchObject({ ok: false, id: 'm1' })
    expect(open({ size: 'huge' })).toMatchObject({ ok: false, id: 'm1' })
    expect(open({ size: 3 })).toMatchObject({ ok: false, id: 'm1' })
    expect(open({ data: 'x'.repeat(MODAL_DATA_MAX_BYTES) })).toMatchObject({
      ok: false,
      id: 'm1',
      error: expect.stringContaining('1 MB'),
    })
    expect(open({ id: undefined })).toMatchObject({ ok: false, id: null })
    expect(open({ id: 7 })).toMatchObject({ ok: false, id: null })
  })

  it('reads the modal page messages', () => {
    expect(checkModalMessage({ type: 'brxsys:modal-context', id: 'c' }, ORIGIN)).toEqual({
      ok: true,
      message: { kind: 'context', id: 'c' },
    })
    expect(checkModalMessage({ type: 'brxsys:modal-close' }, ORIGIN)).toEqual({
      ok: true,
      message: { kind: 'close', result: undefined },
    })
    expect(checkModalMessage({ type: 'brxsys:modal-close', result: { ok: 1 } }, ORIGIN)).toEqual({
      ok: true,
      message: { kind: 'close', result: { ok: 1 } },
    })
    expect(checkModalMessage({ type: 'brxsys:modal-resize', height: 120.2 }, ORIGIN)).toEqual({
      ok: true,
      message: { kind: 'resize', height: 121 },
    })
    expect(checkModalMessage({ type: 'brxsys:modal-title', title: 'x'.repeat(500) }, ORIGIN)).toMatchObject({
      ok: true,
      message: { kind: 'title', title: 'x'.repeat(200) },
    })
  })

  it('refuses bad modal page messages', () => {
    expect(checkModalMessage({ type: 'brxsys:modal-context' }, ORIGIN)).toMatchObject({ ok: false })
    expect(
      checkModalMessage({ type: 'brxsys:modal-close', result: 'x'.repeat(MODAL_DATA_MAX_BYTES) }, ORIGIN),
    ).toMatchObject({ ok: false })
    for (const height of [-1, Number.NaN, Number.POSITIVE_INFINITY, '100', null]) {
      expect(checkModalMessage({ type: 'brxsys:modal-resize', height }, ORIGIN)).toMatchObject({ ok: false })
    }
    expect(checkModalMessage({ type: 'brxsys:modal-title', title: 3 }, ORIGIN)).toMatchObject({ ok: false })
  })

  it('refuses unknown types', () => {
    for (const type of ['brxsys:modal-foo', 'brxsys:modal-opened', 'brxsys:modal-closed', 'brxsys:modal-']) {
      expect(checkModalMessage({ type, id: 'x' }, ORIGIN)).toEqual({
        ok: false,
        id: 'x',
        error: `unknown message type ${type}`,
      })
    }
  })
})
