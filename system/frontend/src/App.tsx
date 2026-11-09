import { useAuth } from './auth/AuthContext'
import { HomePage } from './pages/HomePage'
import { LoginPage } from './pages/LoginPage'

function App() {
  const { status } = useAuth()

  switch (status) {
    case 'loading':
      return <main>Loading…</main>
    case 'anonymous':
      return <LoginPage />
    case 'authenticated':
      return <HomePage />
  }
}

export default App
