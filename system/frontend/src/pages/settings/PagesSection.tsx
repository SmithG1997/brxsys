import {
  Avatar,
  Banner,
  Button,
  Card,
  CardHeader,
  EmptyState,
  Input,
  List,
  ListItem,
  useToast,
} from '@brxsys/ui-kit'
import { PanelsTopLeft, Pin, PinOff, Search } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { usePages, type Page } from '../../package-pages/PagesContext'
import { registeredPageRoute } from '../../package-pages/routes'
import { navigate } from '../../router'

/** Packages register their pages when they start, so the list keeps refreshing. */
const REFRESH_MS = 5000

export function PagesSection() {
  const { pages, error, reload, setPinned } = usePages()
  const toast = useToast()
  const [query, setQuery] = useState('')
  const [pinning, setPinning] = useState<number | null>(null)

  useEffect(() => {
    void reload()
    const timer = window.setInterval(() => void reload(), REFRESH_MS)
    return () => window.clearInterval(timer)
  }, [reload])

  const togglePin = async (page: Page) => {
    setPinning(page.id)
    try {
      await setPinned(page.id, !page.pinned)
    } catch (err) {
      toast({
        message: `Couldn't ${page.pinned ? 'unpin' : 'pin'} ${page.title}: ${err instanceof Error ? err.message : String(err)}`,
        tone: 'rose',
      })
    } finally {
      setPinning(null)
    }
  }

  const needle = query.trim().toLowerCase()
  const shown = (pages ?? [])
    .filter(
      (page) =>
        !needle ||
        page.title.toLowerCase().includes(needle) ||
        page.package.toLowerCase().includes(needle),
    )
    .toSorted((a, b) => a.title.localeCompare(b.title) || a.package.localeCompare(b.package))

  return (
    <>
      <Input
        variant="raised"
        icon={<Search />}
        placeholder="Search pages"
        aria-label="Search pages"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />

      <Card>
        <CardHeader title="Pages" aside={pages && `${pages.length} page${pages.length === 1 ? '' : 's'}`} />
        {error && <Banner title="Couldn't load the pages">{error}</Banner>}
        {pages === null && !error && (
          <div className="settings-loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {pages?.length === 0 && <EmptyState icon={<PanelsTopLeft />} title="No pages" />}
        {pages && pages.length > 0 && shown.length === 0 && (
          <EmptyState icon={<Search />} title="No matching pages" />
        )}
        {shown.length > 0 && (
          <List>
            {shown.map((page) => (
              <ListItem
                key={page.id}
                leading={<Avatar name={page.title} size={36} />}
                title={page.title}
                description={page.package}
                actions={
                  <>
                    <Button size="sm" variant="ghost" onClick={() => navigate(registeredPageRoute(page))}>
                      Open
                    </Button>
                    <Button
                      size="sm"
                      variant={page.pinned ? 'soft' : 'default'}
                      icon={page.pinned ? <PinOff /> : <Pin />}
                      loading={pinning === page.id}
                      onClick={() => void togglePin(page)}
                    >
                      {page.pinned ? 'Unpin' : 'Pin'}
                    </Button>
                  </>
                }
              />
            ))}
          </List>
        )}
      </Card>
    </>
  )
}
