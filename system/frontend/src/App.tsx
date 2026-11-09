import { useEffect, useState } from 'react'

type Health = { status: string; version: string }

function App() {
  const [health, setHealth] = useState<Health | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    fetch('/api/health')
      .then((res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`)
        return res.json() as Promise<Health>
      })
      .then(setHealth)
      .catch((err: Error) => setError(err.message))
  }, [])

  return (
    <main>
      <h1>brxsys</h1>
      {error && <p className="error">Backend unreachable: {error}</p>}
      {health && (
        <p>
          Backend <strong>{health.status}</strong> — v{health.version}
        </p>
      )}
      {!health && !error && <p>Connecting…</p>}
    </main>
  )
}

export default App
