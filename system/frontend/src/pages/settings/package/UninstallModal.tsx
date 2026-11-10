import { Banner, Button, Modal, useToast } from '@brxsys/ui-kit'
import { Trash2 } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { useAuth } from '../../../auth/AuthContext'
import type { Package } from '../../../packages'

export function UninstallModal({
  pkg,
  open,
  onClose,
  onUninstalled,
}: {
  pkg: Package
  open: boolean
  onClose: () => void
  onUninstalled: () => void
}) {
  const { authFetch } = useAuth()
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const name = pkg.name

  const close = () => {
    if (busy) return
    setError(null)
    onClose()
  }

  const uninstall = async () => {
    setBusy(true)
    setError(null)
    try {
      await authFetch(`/api/packages/${encodeURIComponent(name)}`, { method: 'DELETE' })
      toast({ message: `${name} uninstalled` })
      onClose()
      onUninstalled()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open={open}
      onClose={close}
      icon={<Trash2 />}
      tone="rose"
      title={`Uninstall ${name}?`}
      description="Its data is kept, so you can install it again later. Its snapshots are deleted."
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="danger" loading={busy} onClick={() => void uninstall()}>
            Uninstall
          </Button>
        </>
      }
    >
      {error && <Banner title="Couldn't uninstall">{error}</Banner>}
    </Modal>
  )
}
