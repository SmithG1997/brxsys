// pdf.js, loaded only when a PDF is shown (`import('./pdf')`): it and its worker are large.
import { GlobalWorkerOptions, getDocument, type PDFDocumentProxy } from 'pdfjs-dist'
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url'

GlobalWorkerOptions.workerSrc = workerUrl

export type { PDFDocumentProxy, PDFPageProxy, RenderTask } from 'pdfjs-dist'

/** Opens a PDF from its bytes. The caller destroys it when it's no longer shown. */
export function openPdf(data: ArrayBuffer): { promise: Promise<PDFDocumentProxy>; destroy: () => Promise<void> } {
  const task = getDocument({ data: new Uint8Array(data) })
  return { promise: task.promise, destroy: () => task.destroy() }
}
