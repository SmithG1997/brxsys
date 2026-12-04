import { describe, expect, it } from 'vitest'
import { badgeText, notificationLink } from './notifications'

const ORIGIN = 'https://brx.example'

describe('notificationLink', () => {
  it('opens paths and URLs of this origin in the shell', () => {
    expect(notificationLink('/pages/agent/#12', ORIGIN)).toEqual({
      kind: 'app',
      path: '/pages/agent/#12',
    })
    expect(notificationLink(`${ORIGIN}/pages/kanban/?task=3#c`, ORIGIN)).toEqual({
      kind: 'app',
      path: '/pages/kanban/?task=3#c',
    })
    expect(notificationLink(' /pages/agent/ ', ORIGIN)).toEqual({
      kind: 'app',
      path: '/pages/agent/',
    })
  })

  it('opens other sites as they are', () => {
    expect(notificationLink('https://gitlab.example/mr/1', ORIGIN)).toEqual({
      kind: 'external',
      href: 'https://gitlab.example/mr/1',
    })
    expect(notificationLink('//evil.example/x', ORIGIN)).toEqual({
      kind: 'external',
      href: 'https://evil.example/x',
    })
  })

  it("isn't a link without a url, or for other schemes", () => {
    expect(notificationLink(null, ORIGIN)).toBeNull()
    expect(notificationLink('', ORIGIN)).toBeNull()
    expect(notificationLink('  \n ', ORIGIN)).toBeNull()
    expect(notificationLink('javascript:alert(1)', ORIGIN)).toBeNull()
    expect(notificationLink('data:text/html,<b>x</b>', ORIGIN)).toBeNull()
    expect(notificationLink('http://[bad', ORIGIN)).toBeNull()
  })
})

describe('badgeText', () => {
  it('counts unseen notifications, capped', () => {
    expect(badgeText(0)).toBeNull()
    expect(badgeText(1)).toBe('1')
    expect(badgeText(99)).toBe('99')
    expect(badgeText(100)).toBe('99+')
  })
})
