import { describe, expect, it } from 'vitest'
import { fileFromQuery, filesFromData, fullPageUrl, kindOf, packageName, refuseSrc, TEXT_MAX_BYTES } from './files'

describe('refuseSrc', () => {
  it('takes the file store and package URLs', () => {
    for (const src of [
      '/api/files/0123abcdef',
      '/pkg/kanban/api/attachments/12',
      '/pkg/dev_kanban/api/attachments/12?download=1',
      '/pkg/file-viewer/x.mp4',
    ]) {
      expect(refuseSrc(src), src).toBeNull()
    }
  })

  it('refuses everything else', () => {
    for (const src of [
      '',
      'https://example.com/a.png',
      '//example.com/a.png',
      'api/files/abc',
      '/api/auth/package-token',
      '/api/files/',
      '/api/files/abc/meta',
      '/api/files/abc?x=1',
      '/api/files/../auth/login',
      '/api/tokens',
      '/pages/kanban/',
      '/pkg/kanban',
      '/pkg/kanban/',
      '/pkg/kanban/?a=1',
      '/pkg/Kanban/x',
      '/pkg/../api/auth/login',
      '/pkg/kanban/../../api/auth/login',
      '/pkg/kanban/a/./b',
      '/pkg/kanban/a//b',
      '/pkg/kanban/%2E%2e/x',
      '/pkg/kanban/a%2fb',
      '/pkg/kanban/a\\b',
      '/pkg/kanban/a#b',
      '/pkg/kanban/a b',
      '/pkg/kanban/é',
      'javascript:alert(1)',
      `/pkg/kanban/${'a'.repeat(2048)}`,
    ]) {
      expect(refuseSrc(src), src).not.toBeNull()
    }
  })
})

describe('kindOf', () => {
  it('goes by the content type first', () => {
    expect(kindOf({ src: '', name: 'a.bin', contentType: 'image/png' })).toBe('image')
    expect(kindOf({ src: '', name: 'a', contentType: 'video/mp4' })).toBe('video')
    expect(kindOf({ src: '', name: 'a', contentType: 'audio/mpeg' })).toBe('audio')
    expect(kindOf({ src: '', name: 'a', contentType: 'application/pdf' })).toBe('pdf')
    expect(kindOf({ src: '', name: 'a', contentType: 'application/json; charset=utf-8' })).toBe('text')
    expect(kindOf({ src: '', name: 'a', contentType: 'application/ld+json' })).toBe('text')
    expect(kindOf({ src: '', name: 'a', contentType: 'text/markdown' })).toBe('text')
    expect(kindOf({ src: '', name: 'a.png', contentType: 'application/zip' })).toBe('other')
    expect(kindOf({ src: '', name: 'a.png', contentType: 'image/tiff' })).toBe('other')
  })

  it('goes by the extension without a useful content type', () => {
    expect(kindOf({ src: '', name: 'Photo.JPG' })).toBe('image')
    expect(kindOf({ src: '', name: 'clip.webm', contentType: 'application/octet-stream' })).toBe('video')
    expect(kindOf({ src: '', name: 'song.mp3' })).toBe('audio')
    expect(kindOf({ src: '', name: 'doc.pdf' })).toBe('pdf')
    expect(kindOf({ src: '', name: 'main.rs' })).toBe('text')
    expect(kindOf({ src: '', name: 'Dockerfile' })).toBe('text')
    expect(kindOf({ src: '', name: 'archive.zip' })).toBe('other')
    expect(kindOf({ src: '', name: 'noextension' })).toBe('other')
  })

  it('doesn’t go by the size the opener passed, which can be forged', () => {
    expect(kindOf({ src: '', name: 'a.json', size: TEXT_MAX_BYTES + 1 })).toBe('text')
    expect(kindOf({ src: '', name: 'a.txt', contentType: 'text/plain', size: 1e12 })).toBe('text')
  })
})

describe('openers’ data', () => {
  it('reads the modal data', () => {
    const files = [{ src: '/api/files/a', name: 'a.png' }, { src: '/api/files/b' }, 'junk', { name: 'no src' }]
    expect(filesFromData({ files, index: 1 })).toEqual({
      files: [
        { src: '/api/files/a', name: 'a.png' },
        { src: '/api/files/b', name: 'b' },
      ],
      index: 1,
    })
    expect(filesFromData({ files, index: 9 })?.index).toBe(1)
    expect(filesFromData({ files, index: -3 })?.index).toBe(0)
    expect(filesFromData({ files: [] })).toBeNull()
    expect(filesFromData(null)).toBeNull()
  })

  it('reads the full page query, and builds it', () => {
    const file = { src: '/pkg/kanban/api/attachments/3', name: 'a b&c.pdf', contentType: 'application/pdf', size: 12 }
    const url = fullPageUrl(file, 'file-viewer')
    expect(url.startsWith('/pages/file-viewer/view?')).toBe(true)
    expect(fileFromQuery(url.slice(url.indexOf('?')))).toEqual(file)
    expect(fileFromQuery('?src=%2Fapi%2Ffiles%2Fabc')).toEqual({ src: '/api/files/abc', name: 'abc' })
    expect(fileFromQuery('')).toBeNull()
    // Sizes no file has are dropped.
    expect(fileFromQuery('?src=%2Fapi%2Ffiles%2Fabc&size=99999999999999999999')?.size).toBeUndefined()
    expect(fileFromQuery('?src=%2Fapi%2Ffiles%2Fabc&size=1.5')?.size).toBeUndefined()
    expect(fileFromQuery('?src=%2Fapi%2Ffiles%2Fabc&size=-1')?.size).toBeUndefined()
  })

  it('knows its own package name', () => {
    expect(packageName('/pkg/dev_file-viewer/view')).toBe('dev_file-viewer')
    expect(packageName('/view')).toBe('file-viewer')
  })
})
