import { Card, CardHeader } from '@brxsys/ui-kit'

/** The provider has only a settings page (`/settings`), which the system shows in its settings. */
export default function App() {
  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      <Card>
        <CardHeader title="Account" />
      </Card>
    </div>
  )
}
