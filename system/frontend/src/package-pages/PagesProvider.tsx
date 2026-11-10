import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { useAuth } from '../auth/AuthContext'
import { PagesContext, type Page, type PagesContextValue } from './PagesContext'

/** Loads the pages once and shares them, so pinning in settings updates the top bar right away. */
export function PagesProvider({ children }: { children: ReactNode }) {
  const { authFetch } = useAuth()
  const [pages, setPages] = useState<Page[] | null>(null)
  const [error, setError] = useState<string | null>(null)

  const load = useCallback(
    (isCurrent: () => boolean = () => true) =>
      authFetch<Page[]>('/api/pages?kind=page').then(
        (list) => {
          if (!isCurrent()) return
          setPages(list)
          setError(null)
        },
        (err: unknown) => {
          if (isCurrent()) setError(err instanceof Error ? err.message : String(err))
        },
      ),
    [authFetch],
  )
  const reload = useCallback(() => load(), [load])

  useEffect(() => {
    let current = true
    void load(() => current)
    return () => {
      current = false
    }
  }, [load])

  const setPinned = useCallback(
    async (id: number, pinned: boolean) => {
      await authFetch<Page>(`/api/pages/${id}`, { method: 'PATCH', body: { pinned } })
      await reload()
    },
    [authFetch, reload],
  )

  const value = useMemo<PagesContextValue>(
    () => ({ pages, error, reload, setPinned }),
    [pages, error, reload, setPinned],
  )

  return <PagesContext value={value}>{children}</PagesContext>
}
