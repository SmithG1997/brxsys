import { copyText } from '@brxsys/ui-kit'

/**
 * Copies a value that may still have to be fetched. Call it straight from the click handler, with
 * nothing awaited before it: Safari (iOS above all) only lets a page write to the clipboard during
 * the user's gesture, and a fetch first would end it. A value that's still on its way is handed to
 * the clipboard as a promise in a `ClipboardItem`, which Safari and Chromium accept and wait for.
 * Where that's missing or refused, it waits for the value and copies it the usual way.
 */
export async function copyValue(value: string | Promise<string>): Promise<boolean> {
  if (typeof value === 'string') return copyText(value)
  if (window.isSecureContext && navigator.clipboard?.write && typeof ClipboardItem !== 'undefined') {
    try {
      const blob = value.then((text) => new Blob([text], { type: 'text/plain' }))
      // A failed fetch is reported below; this keeps it from also showing as unhandled.
      blob.catch(() => {})
      await navigator.clipboard.write([new ClipboardItem({ 'text/plain': blob })])
      return true
    } catch {
      // Not allowed, or the value couldn't be fetched: the error, if any, comes from the next line.
    }
  }
  return copyText(await value)
}
