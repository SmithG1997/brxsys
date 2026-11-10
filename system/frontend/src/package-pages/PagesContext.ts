import { createContext, use } from 'react'

/** A page a package registered: a URL inside it the shell can show. */
export type Page = {
  id: number
  package: string
  /** `page`s are listed and can be pinned; `settings` pages are sections of the package's settings. */
  kind: 'page' | 'settings'
  /** Settings pages' route in the package's settings: /settings/packages/<package>/<name>. */
  name: string | null
  path: string
  title: string
  /** Where it opens, through the system's proxy. */
  url: string
  pinned: boolean
  pinned_at: string | null
  created_at: string
  updated_at: string
}

export type PagesContextValue = {
  /** Every page (not settings pages), pinned ones first in pin order; null until loaded. */
  pages: Page[] | null
  error: string | null
  reload: () => Promise<void>
  setPinned: (id: number, pinned: boolean) => Promise<void>
}

export const PagesContext = createContext<PagesContextValue | null>(null)

export function usePages(): PagesContextValue {
  const pages = use(PagesContext)
  if (!pages) throw new Error('usePages must be used inside <PagesProvider>')
  return pages
}
