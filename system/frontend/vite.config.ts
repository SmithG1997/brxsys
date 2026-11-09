import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

const backendUrl = process.env.BACKEND_URL ?? 'http://127.0.0.1:3000'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react()],
  resolve: {
    // @brxsys/ui-kit is linked from the workspace; make sure it shares this app's React.
    dedupe: ['react', 'react-dom'],
  },
  server: {
    host: '0.0.0.0',
    port: Number(process.env.FRONTEND_PORT ?? 5173),
    strictPort: true,
    // Packages call the system by its alias on the package network (docker.rs SYSTEM_ALIAS).
    allowedHosts: ['brxsys-system'],
    proxy: {
      // ws: dev clients connect their tunnel at /api/tunnels/connect.
      '/api': { target: backendUrl, ws: true },
      // Packages, including their WebSockets. xfwd passes the browser's address on to them.
      '/pkg': { target: backendUrl, ws: true, xfwd: true },
    },
  },
})
