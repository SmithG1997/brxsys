# Demo app

The smallest brxsys package, the example to start a new one from: a Rust backend (`backend/`) that
registers the app's pages with the system and serves the frontend, and a React frontend
(`frontend/`) built on `@brxsys/ui-kit`. It has a page (`/`, which can be pinned in the shell) and a
settings page (`/settings`, shown in the system's settings).

## Running it

`docker-compose.yml` runs it in development, with hot reload, and tunnels it into a running system
as `dev_demo_app`; its header says how. Then open `http://localhost:8080/pkg/dev_demo_app/`.

## Phones

Package pages are used on phones too, inside the system's frame. The conventions are in the
ui-kit's README, under [Phones and touch screens](../ui-kit/README.md#phones-and-touch-screens).
This app shows them:

- `frontend/index.html` has the viewport meta every app uses (no page zoom, `viewport-fit=cover`,
  `interactive-widget=resizes-content`).
- `frontend/src/index.css` changes its layout at the kit's phone breakpoint, `@media (width <
  640px)`, written out since CSS variables can't be used in media queries. Use the kit's
  breakpoints rather than your own, so every package switches at the same widths.
- The kit's components already handle phones: `Container` pads 16px and around the notch,
  `Modal` opens as a bottom sheet, `Table` scrolls sideways inside its box, fields are 16px so iOS
  doesn't zoom in, and buttons get a 40×40px hit area on touch screens. Inputs or buttons you
  style yourself need the same.
- Nothing is shown only on hover: wrap hover-only reveals in `@media (hover: hover)` and show them
  by default otherwise.

Check pages at 375×667: nothing scrolls sideways, every action can be reached by touch, and forms
still work with the on-screen keyboard open.
