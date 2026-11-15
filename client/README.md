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
