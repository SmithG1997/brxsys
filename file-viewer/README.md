# file-viewer

Previews files for the other packages: images (zoom and pan), video and audio (streamed, so they
start at once and seek), PDFs (pdf.js), text, and a Download for anything else. Other packages
don't preview files themselves: they open this package's page in a shell modal, usually with
`previewFiles` from `@brxsys/client` (see its README), which finds the viewer by the manifest label
`"brxsys.file-viewer": "1"`.

## Opening it

- In a modal: `session.openModal('/pkg/file-viewer/view', { size: 'full', data: { files, index } })`.
- Full page, one file: `/pages/file-viewer/view?src=<src>&name=<name>&type=<content type>` (and
  `size`), e.g. from the viewer's "Open in new tab".
- A file is `{ src, name, contentType?, size? }`. `src` is a path on the system's origin, and only
  `/api/files/<id>` (the system file store) and `/pkg/<package>/<path>` (a package's own file URL)
  are allowed: other origins, `..` (also encoded), other `/api/` paths are refused, by the page
  (`frontend/src/files.ts`) and the backend (`backend/src/source.rs`) alike.

## How the bytes get to the browser

- Images, PDFs and text (at most 2 MB) are fetched by the page with `session.fetch` straight from
  `src`, as the user, and shown from object URLs that are revoked when the file isn't shown.
- Video and audio can't send a token. The page asks the backend for a ticket, `POST api/streams
  { src, name? }` → `{ url: "api/streams/<ticket>", expires_in }`, and gives the player that URL.
  `GET`/`HEAD api/streams/<ticket>` need no token: the backend fetches `src` from the system as
  the ticket's user (the file store with the package token, a package URL through the proxy with
  `brxsys-for-user`), passes `Range`/`If-Range` through and streams the answer back as it comes
  (200/206/416 with the length, range, type, ETag and Last-Modified headers). Tickets are 128 random
  bits, tied to the user and the `src`, valid for 12 hours, in memory (gone on a restart; the page
  asks again). Only `video/*` and `audio/*` are `inline`; anything else is an attachment.
- Download uses a ticket too, with `?download=1` (an attachment under the file's name), so large
  files are never held in the page.

## Development

`docker compose up -d --build` with `BRXSYS_API_TOKEN` in `.env`, like the other packages; it's
tunnelled in as `dev_file-viewer`. Checks: `cargo test` and `cargo clippy --all-targets` in
`backend/`, `npx tsc -b`, `pnpm -s lint` and `pnpm -s test` in `frontend/`.
