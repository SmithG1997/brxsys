# brxsys dev client

Tunnels an app under development to a brxsys system, so it's served at `/pkg/<name>/` as if it
were installed. It runs next to the app in the app's dev compose, connects to the system over a
WebSocket and forwards the system's requests (including WebSockets) to the app. The tunnel exists
while the dev client is connected; it reconnects on its own. The dev client and the system have to
speak the same tunnel protocol: if they don't, the tunnel is refused, saying which one to update.

## Configuration

| Variable           | Example                         | |
|--------------------|---------------------------------|-|
| `BRXSYS_SERVER`    | `http://brxsys-system:8080`     | The system's address. With `https://`, the tunnel uses `wss://` and needs a publicly trusted certificate. |
| `BRXSYS_API_TOKEN` | `bxu_...`                       | A personal API token (system settings → API tokens). |
| `TARGET`           | `http://app:8080`               | The app, as the dev client reaches it. |
| `MANIFEST`         | `/manifest.json` (default)      | The app's `manifest.json`, mounted in. Mount the icon it names next to it (e.g. `/icon.svg`); without it the system shows a default icon. |
| `NAME_PREFIX`      | `dev_`                          | Optional. Tunnels the app as `<prefix><name>`, e.g. while it's also installed. |

## Running it here

`docker-compose.yml` runs the dev client from source next to `demo-app` (the hello world image).
The system and the dev client share the external `brxsys` network:

```sh
docker network create brxsys          # once
(cd ../system && docker compose up -d)
echo BRXSYS_API_TOKEN=bxu_... > .env
docker compose up
```

The demo is then at http://localhost:8080/pkg/dev_hello_world/.
`docker-compose.release.yml` does the same with the release image.
