import { ChatPage } from './chat/ChatPage'
import { SettingsPage } from './Settings'

/** The app's settings page (`/settings`), which the system shows in the app's settings. Paths are
 * relative to wherever the app is served, so only the end is checked. */
const isSettings = () => /\/settings\/?$/.test(window.location.pathname)

export default function App() {
  if (isSettings()) return <SettingsPage />

  return <ChatPage />
}
