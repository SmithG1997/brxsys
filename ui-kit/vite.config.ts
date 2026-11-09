import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// Serves the component gallery in demo/ for working on the kit in isolation.
export default defineConfig({
  root: 'demo',
  plugins: [react()],
})
