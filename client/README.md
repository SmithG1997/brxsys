# @brxsys/client

Browser helpers for package pages running inside the brxsys shell.

A package page loads anonymously. To act as the signed-in user, it asks the frame embedding it
for a token: a short-lived token for that user inside this package, refreshed before it expires.
The embedding frame (the shell, or a package page embedding other packages) decides which package
the page is; the page never says it.

```ts
import { createSession } from '@brxsys/client'

const session = createSession()
// Calls through the system's proxy carry the user: the package's backend gets
// X-Brxsys-User, X-Brxsys-Username and X-Brxsys-Source-Pkg.
const res = await session.fetch('api/me')
```

`session.getState()` / `session.subscribe()` work with React's `useSyncExternalStore`.

Background tabs throttle or freeze the refresh timer, so `session.fetch` waits for a fresh token
when the current one has run out (or is about to), asks again when the page comes back
(`visibilitychange`, `pageshow`, `online`), and retries a request refused with 401 once with a
fresh token. When the fresh token is refused too, refused requests aren't retried for a while
(10 s, doubling up to a minute), so a lost login doesn't ask for a token on every call. A token that
came meanwhile is still tried, and requests other than `GET` still ask for one.

Embedding other packages' pages (e.g. a dashboard):

```ts
import { packageUrl } from '@brxsys/client'

const host = session.frameHost()
iframe.src = packageUrl('weather', '/widget')
const unregister = host.register(iframe, 'weather')
```

The host answers only iframes registered with it, while they show a page of their package on the
system's origin.

## Modals

A page can ask the shell to open a page of any package on this system in a modal on top of
everything, e.g. the file viewer with a file. The shell owns the modal (backdrop, size, focus,
Escape, phones); the page in it is an ordinary package page with a token of its own package.

```ts
import { packageUrl } from '@brxsys/client'

try {
  const { result } = await session.openModal(packageUrl('file-viewer', '/view'), {
    size: 'full', // 'small' | 'medium' (the default) | 'large' | 'full'
    data: { files: [...] }, // any JSON, at most 1 MB serialized
  })
  // `result` is what the modal page closed with; undefined when the user dismissed it.
} catch {
  // The shell refused, or there's no shell (the page isn't embedded): open it in a new tab instead.
}
```

- The URL must be a page of an installed package on this origin, `/pkg/<package>/<path>`
  (relative URLs are resolved against the page's). Other origins, `/api/...`, `javascript:` and
  packages that aren't installed are refused.
- `full` is the whole viewport (a lightbox). Below 640 px wide every size is full-screen.
- Modals stack: a page in a modal can open another one on top. Escape closes the top one.
- The shell closes a modal on Escape in its own document, a click on the backdrop (not for
  `full`), and a × button it always draws in the top right corner, over the page. **A modal page
  leaves that corner free** (about 44 × 44 px), also for `full`, where the button sits over the
  page's own top bar. When the opener page goes (the user navigates the shell, or the opener
  navigates away), its modals close. On close, focus goes back to the element in the opener page
  that had it when the page asked.

In the page shown in the modal:

```ts
import { getModal } from '@brxsys/client'

const modal = getModal() // null when the page isn't shown in a modal
if (modal) {
  const { opener, data } = await modal.context() // opener: the opening page's package, per the shell
  modal.setTitle('Photo.jpg') // the dialog's accessible name
  modal.resize(content.offsetHeight) // small and medium modals grow to the content, up to the viewport
  modal.close({ chosen: 'a' }) // or close() without a result
}
```

`getModal()` also closes the modal on Escape in the page (a keydown in an iframe never reaches the
shell), unless a handler called `preventDefault()` on it, or a `<dialog>` or popover of the page's
own is open. In a modal page that doesn't call `getModal()`, the shell does the same itself; while
the page loads, focus stays on the × so Escape works then too. `close(result)` throws when `result`
isn't JSON or is over 1 MB as JSON, and the modal stays open. Small and medium modals are at least
120 px high, whatever `resize` says.

The protocol, in `src/protocol.ts`: messages on the system's origin, posted to `window.parent`.

| Message | From → to | Answer |
|---|---|---|
| `brxsys:modal-open` `{ id, url, size?, data? }`, with a `MessagePort` | opener → shell | on the port: `brxsys:modal-opened` `{ id }` or `brxsys:modal-error` `{ id, error }`, later `brxsys:modal-closed` `{ id, result? }` |
| `brxsys:modal-context` `{ id }`, with a `MessagePort` | modal page → shell | on the port: `brxsys:modal-context` `{ id, opener, data }` or `{ id, error }` |
| `brxsys:modal-close` `{ result? }` | modal page → shell | none |
| `brxsys:modal-resize` `{ height }` | modal page → shell | none |
| `brxsys:modal-title` `{ title }` | modal page → shell | none |

The shell answers only frames it shows itself (the package page, and modals), while they show
their package, and takes the opener's package from the frame, never from the message. A modal's
frame is named `brxsys-modal-<n>`, which is how `getModal()` knows it's in one.

## Previewing files

`previewFiles` shows files in the file viewer package (any package whose manifest has the label
`"brxsys.file-viewer": "1"`; found through the system's package list, `GET
/api/packages?label=brxsys.file-viewer=1`, which a package page's token may read):

```ts
import { previewFiles } from '@brxsys/client'

button.onclick = () =>
  void previewFiles(session, [
    { src: '/api/files/3f2a…', name: 'photo.jpg', contentType: 'image/jpeg', size: 182_311 },
    { src: '/pkg/kanban/api/attachments/12', name: 'notes.pdf' },
  ], 0)
```

- A file's `src` is a path on the system's origin, and only `/api/files/<id>` (the system file
  store) and `/pkg/<package>/<path>` (a package's own file URL, fetched as the user) are shown;
  the viewer refuses anything else. `contentType` and `size` are optional.
- It opens `/pkg/<viewer>/view` in a `full` modal with `{ files, index }` as its data, and
  resolves when it closes. Without a shell (the page isn't embedded) it opens the viewer's full
  page for the file in a new tab (`/pages/<viewer>/view?src=…&name=…&type=…`, also
  `fileViewerPage`); without a viewer installed it downloads the file. Call it from a click, so
  the browser allows the new tab.
