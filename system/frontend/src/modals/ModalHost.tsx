import {
  MODAL_CLOSED,
  MODAL_CONTEXT,
  MODAL_ERROR,
  MODAL_FRAME_NAME,
  MODAL_OPENED,
  isModalMessage,
  showsPackage,
  type ModalContextAnswer,
  type ModalOpenAnswer,
  type ModalSize,
} from '@brxsys/client'
import { IconButton, cx } from '@brxsys/ui-kit'
import { X } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { PackageFrame } from '../components/PackageFrame'
import { checkModalMessage } from './messages'
import { ModalFramesContext, type ModalFrames } from './ModalFramesContext'

/** How many modals may be open at once, so a page can't stack them up without end. */
const MAX_MODALS = 10

type OpenModal = {
  key: number
  /** The open request's id and port: the opener's answers go there. */
  id: string
  port: MessagePort
  /** The frame that asked, and the document in it that did: the modal closes when either goes. */
  opener: HTMLIFrameElement
  openerWindow: Window
  /** The opener's package, as the shell knows the frame. */
  openerPkg: string
  pkg: string
  url: string
  size: ModalSize
  data: unknown
  title: string | null
  height: number | null
}

/** The name of a modal's iframe, which also tells its page it's in a modal (see `getModal`). */
const frameName = (key: number) => `${MODAL_FRAME_NAME}-${key}`

/**
 * Shows the modals that package pages ask for (`openModal` in `@brxsys/client`), each a `<dialog>`
 * with another package's page in a frame. Only the frames the shell itself shows ask: the package
 * page's, and the modals' own (a modal can open another on top), while they show their package.
 * Mounted once around the shell.
 */
export function ModalHost({ children }: { children: ReactNode }) {
  const frames = useRef(new Map<HTMLIFrameElement, string>())
  // The source of truth, changed outside React's updates (the answers go out right away); `modals`
  // is its copy for rendering.
  const stack = useRef<OpenModal[]>([])
  const [modals, setModals] = useState<OpenModal[]>([])
  const nextKey = useRef(1)
  // Where focus goes once the closed modals are gone: the frame that opened the last one closed.
  const focusAfter = useRef<HTMLIFrameElement | null>(null)

  const host = useMemo(() => {
    const update = () => setModals([...stack.current])

    /** Closes the modals `which` picks and every modal opened from them, telling their openers. */
    const closeWhere = (which: (modal: OpenModal) => boolean, result?: unknown) => {
      const closing = new Set(stack.current.filter(which))
      if (closing.size === 0) return
      // Modals opened from a closing modal's frame close too (dismissed), and theirs.
      for (let grew = true; grew; ) {
        grew = false
        for (const modal of stack.current) {
          if (closing.has(modal)) continue
          if ([...closing].some((parent) => modal.opener.name === frameName(parent.key))) {
            closing.add(modal)
            grew = true
          }
        }
      }
      // The lowest one closing is the one that was asked for; focus goes back to its opener.
      const lowest = stack.current.find((modal) => closing.has(modal))!
      for (const modal of [...closing].reverse()) {
        const answer: ModalOpenAnswer = { type: MODAL_CLOSED, id: modal.id }
        if (which(modal) && result !== undefined) answer.result = result
        modal.port.postMessage(answer)
        modal.port.close()
      }
      stack.current = stack.current.filter((modal) => !closing.has(modal))
      focusAfter.current = lowest.opener
      update()
    }

    const onMessage = (event: MessageEvent) => {
      if (event.origin !== window.location.origin || !isModalMessage(event.data)) return
      const source = event.source as Window | null
      const iframe = [...frames.current.keys()].find((frame) => frame.contentWindow === source)
      if (!source || !iframe) return
      const pkg = frames.current.get(iframe)!
      const [port] = event.ports as readonly (MessagePort | undefined)[]
      const checked = checkModalMessage(event.data as { type: string }, window.location.origin)
      const refuse = (id: string | null, error: string) => {
        if (!port) return
        const answer: ModalOpenAnswer | ModalContextAnswer =
          event.data.type === MODAL_CONTEXT
            ? { type: MODAL_CONTEXT, id: id ?? '', error }
            : { type: MODAL_ERROR, id: id ?? '', error }
        port.postMessage(answer)
        port.close()
      }
      if (!checked.ok) return refuse(checked.id, checked.error)
      const { message } = checked
      const id = 'id' in message ? message.id : null
      if (!showsPackage(source, pkg)) return refuse(id, `the frame isn't showing ${pkg}`)

      if (message.kind === 'open') {
        if (!port) return
        if (stack.current.length >= MAX_MODALS) return refuse(id, `at most ${MAX_MODALS} modals can be open`)
        const modal: OpenModal = {
          key: nextKey.current++,
          id: message.id,
          port,
          opener: iframe,
          openerWindow: source,
          openerPkg: pkg,
          pkg: message.pkg,
          url: message.url,
          size: message.size,
          data: message.data,
          title: null,
          height: null,
        }
        // The opener's document going (it navigated, or the frame was reloaded) closes its modals.
        source.addEventListener('pagehide', () => closeWhere((open) => open.openerWindow === source), {
          once: true,
        })
        stack.current = [...stack.current, modal]
        port.postMessage({ type: MODAL_OPENED, id: modal.id } satisfies ModalOpenAnswer)
        update()
        return
      }

      // The rest only from a modal's own frame, about that modal.
      const modal = stack.current.find((open) => frameName(open.key) === iframe.name)
      if (!modal) return refuse(id, "the frame isn't a modal")
      switch (message.kind) {
        case 'context':
          port?.postMessage({
            type: MODAL_CONTEXT,
            id: message.id,
            opener: modal.openerPkg,
            data: modal.data,
          } satisfies ModalContextAnswer)
          port?.close()
          break
        case 'close':
          closeWhere((open) => open === modal, message.result)
          break
        case 'resize':
        case 'title':
          stack.current = stack.current.map((open) =>
            open !== modal
              ? open
              : message.kind === 'resize'
                ? { ...open, height: message.height }
                : { ...open, title: message.title },
          )
          update()
          break
      }
    }

    const frameRegistry: ModalFrames = {
      register(iframe, pkg) {
        frames.current.set(iframe, pkg)
        return () => {
          if (frames.current.get(iframe) !== pkg) return
          frames.current.delete(iframe)
          // The opener frame is gone (the shell navigated away from it): its modals close.
          closeWhere((open) => open.opener === iframe)
        }
      },
    }
    return { onMessage, closeWhere, frameRegistry }
  }, [])

  useLayoutEffect(() => {
    window.addEventListener('message', host.onMessage)
    return () => window.removeEventListener('message', host.onMessage)
  }, [host])

  // Back to the frame that opened the closed modal, once it's gone: a removed dialog doesn't give
  // focus back by itself.
  useLayoutEffect(() => {
    const frame = focusAfter.current
    focusAfter.current = null
    if (frame?.isConnected) frame.focus()
  }, [modals])

  return (
    <ModalFramesContext.Provider value={host.frameRegistry}>
      {children}
      {modals.map((modal) => (
        <ModalDialog
          key={modal.key}
          modal={modal}
          onDismiss={() => host.closeWhere((open) => open.key === modal.key)}
        />
      ))}
    </ModalFramesContext.Provider>
  )
}

/** One modal: a `<dialog>` with the package page in a frame, and a close button the page can't hide. */
function ModalDialog({ modal, onDismiss }: { modal: OpenModal; onDismiss: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [loaded, setLoaded] = useState(false)
  const { size, height } = modal
  const label = modal.title || modal.pkg

  useLayoutEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal()
  }, [])

  // Small and medium modals grow to their page's content, up to the viewport (the stylesheet caps it).
  const style =
    height !== null && (size === 'small' || size === 'medium')
      ? ({ '--shell-modal-height': `${height}px` } as CSSProperties)
      : undefined

  return (
    <dialog
      ref={dialog}
      className={cx('shell-modal', `shell-modal--${size}`)}
      aria-label={label}
      style={style}
      // Escape on the shell's document: the browser sends it to the top modal only.
      onCancel={(event) => {
        event.preventDefault()
        onDismiss()
      }}
      // Closed by the browser anyway (e.g. Escape pressed again before the cancel event is allowed).
      onClose={onDismiss}
      onClick={(event) => {
        // The frame and the button cover the box, so a click on the dialog itself is on the backdrop.
        if (size !== 'full' && event.target === event.currentTarget) onDismiss()
      }}
    >
      {!loaded && <span className="bx-spinner shell-modal-spinner" aria-label="Loading" />}
      <PackageFrame
        className="shell-modal-frame"
        pkg={modal.pkg}
        src={modal.url}
        title={label}
        name={frameName(modal.key)}
        onLoadedChange={setLoaded}
      />
      <IconButton
        className="shell-modal-close"
        size="sm"
        label="Close"
        icon={<X />}
        onClick={onDismiss}
      />
    </dialog>
  )
}
