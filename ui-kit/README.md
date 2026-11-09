# @brxsys/ui-kit

The shared look for the system UI and every package UI. The design source is the Penpot export at `.drafts/ui.penpot` (the "UI library" page).

## Use it from a workspace project

The repo root is a pnpm workspace. Add the project to `pnpm-workspace.yaml`, then:

```sh
pnpm add '@brxsys/ui-kit@workspace:*'
```

```tsx
import '@brxsys/ui-kit/styles.css' // once, at the entry point
import { Button, Card, CardHeader } from '@brxsys/ui-kit'
import { Plus } from '@brxsys/ui-kit/icons' // lucide icons
```

The kit ships TypeScript and CSS sources with no build step; the consuming app's Vite build compiles them. In Vite, set `resolve.dedupe: ['react', 'react-dom']` so the kit and the app share one React.

For Docker builds the project needs the repo root as its context. See `system/.docker/` for the dev (bind-mount) and release (multi-stage) setup.

## What's inside

- `src/styles/tokens.css`: colours, type, spacing, radius and shadows as `--bx-*` CSS variables. Dark mode is `data-theme="dark"` on `<html>`. `useTheme()` / `setTheme()` switch it and remember the choice.
- `src/styles/*.css`: plain `bx-*` classes. The React components are thin wrappers around them, so a page without React can use the classes directly.
- `src/components/`:
  - buttons: `Button`, `IconButton`, `LinkButton`;
  - status: `Pill`, `Chip`, `NavItem`, `Avatar`, `IconCircle`, `Brand`;
  - forms: `Field`, `Input`, `CopyField`, `Select`, `Toggle`, `Checkbox`;
  - layout: `Container`, `PageHeader`, `Card`, `Stat`, `Meter`;
  - lists: `List`, `DescriptionList`, `Table`, `Steps`;
  - feedback: `Modal`, `Banner`, `EmptyState`, `CodeBlock`, toasts via `ToastProvider` / `useToast`.

Colour only carries status: blue means working, peach means it's your turn, green means healthy, and rose means it needs a look. Accent marks selection and identity.

## Gallery

```sh
pnpm --filter @brxsys/ui-kit dev
```

This serves `demo/`, a page showing every component in both themes.
