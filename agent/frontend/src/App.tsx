import { Card, CardHeader, Container, PageHeader } from '@brxsys/ui-kit'

/** The app's settings page (`/settings`), which the system shows in the app's settings. Paths are
 * relative to wherever the app is served, so only the end is checked. */
const isSettings = () => /\/settings\/?$/.test(window.location.pathname)

export default function App() {
  if (isSettings()) {
    // No page margins: the system's settings column already places it.
    return (
      <div className="settings">
        <Card>
          <CardHeader title="Preferences" />
        </Card>
      </div>
    )
  }

  return (
    <Container className="page">
      <PageHeader title="Agent" />
    </Container>
  )
}
