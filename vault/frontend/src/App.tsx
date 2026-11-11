import { Card, CardHeader, EmptyState } from '@brxsys/ui-kit'
import { KeyRound } from '@brxsys/ui-kit/icons'

/** The vault has only a settings page (`/settings`), which the system shows in its settings: the
 * stored secrets. */
export default function App() {
  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      <Card>
        <CardHeader title="Secrets" />
        <EmptyState icon={<KeyRound />} title="No secrets yet" />
      </Card>
    </div>
  )
}
