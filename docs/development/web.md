# Running the MeshDrive console

Use Linux, Rust 1.100.1, Node 24.22.3 or a later 24.x release, npm 11, OpenSSL, Docker Compose and the [existing lab prerequisites](environment.md). The Vite output contains no deployment settings. Run from the repository root.

```bash
cargo build --workspace --locked
cd apps/web
npm ci
npm run format
npm run lint
npm run typecheck
npm test
npm run build
cd ../..
lab="$(mktemp -d)/cluster"
python3 deploy/demo.py --cluster "$lab" --web apps/web/dist
```

The printed HTTPS address includes a dynamically allocated port. Verify the CA fingerprint through a trusted channel. Trust only the public `$lab/ca.pem` using the browser or operating system's certificate manager in an isolated development profile. Keep the CA private key offline. Never bypass certificate warnings or import private keys into the console. Browser JavaScript cannot configure the SDK's custom trust store.

Visit `https://127.0.0.1:<printed-port>/console/`. Enter the disposable admin token from the private file `$lab/c/state/admin.token` through the masked form. Do not put it on a command line or in screenshots. The session API is at `/browser/session` on this same origin. The SDK continues using `/api/v1`.

## Development

```bash
cd apps/web
npm run dev -- --outDir "$lab/c/web"
```

This starts the Vite watch builder. Reload the same HTTPS URL after a successful rebuild. The coordinator is the development HTTP server. There is no separate proxy, cross-origin exception, hot reload socket or untrusted HTTP login. Use only the disposable lab web directory for watch output. Old hashed files may remain there. Ctrl+C stops the watcher.

```mermaid
flowchart LR
  Source[React and TypeScript] --> Watch[Vite watch]
  Watch --> Files[Lab c/web directory]
  Files --> Mount[Coordinator data mount]
  Browser -->|HTTPS loopback| Coordinator
  Coordinator --> Mount
  Coordinator -->|Internal network| Nodes
```

From the web directory, run `npx playwright install chromium` and `npm run test:e2e`. Alternatively set `CHROMIUM_PATH` to an installed Chromium-family executable. Build Rust and the web app first. Playwright provisions a separate temporary Compose project, derives a test-only certificate exception scoped to its fresh leaf public key and removes the project after testing. This exercises TLS with a disposable trust fixture. It does not test manual CA installation.

Stop the development lab with `docker compose --project-directory "$lab" -f "$lab/compose.yaml" down --rmi local`. Remove its temporary CA trust and dispose of private lab files when finished. Stop does not erase persisted state. Never use real data in this demonstration.

## Production-style serving

Run `npm ci` and `npm run build` in `apps/web`. Deploy the entire `dist/` tree as a dedicated, trusted directory readable by the coordinator. Keep it separate from secrets and uploads. Deploy complete releases together. No Node runtime is needed on the server. Add this table to the existing [secure configuration](../security/secure-cluster.md), adjusting the values for the actual TLS listener.

```toml
[web]
root = "/srv/meshdrive/web"
origin = "https://storage.example.org:9000"
idle_seconds = 900
```

Use a canonical origin with no path, trailing slash or default port. Issue a certificate covering the hostname and trust its CA. Visit `https://storage.example.org:9000/console/`. The secure coordinator rejects invalid origin, timeout, missing index or development mode at startup. Omit the table to disable all web routes. GET navigation under the console falls back to index.html. Only flat JS and CSS build names under `/console/assets/` are served as assets. New asset types require an explicit serving decision. API errors never fall back to HTML.

```mermaid
flowchart TB
  Build[Locked npm build] --> Release[Trusted dist directory]
  User[Browser with private CA trust] -->|HTTPS| Listener[Coordinator TLS listener]
  Listener --> Static[Console navigation and assets]
  Static --> Release
  Listener --> API[Browser API]
  API --> Services[Existing coordinator services]
```

The Compose helper copies the build to `c/web` under the existing coordinator mount and writes the origin into its configuration. Nodes receive no assets. The lab uses one host and short-lived certificates. It is not a production deployment prescription.

## Checking changes to the console

After building, run these commands from `apps/web`. Use an empty, private screenshot directory. The environment variable enables full-page captures of a disposable lab, including operational identifiers.

```bash
MESHDRIVE_SCREENSHOTS="$(mktemp -d)" npm run test:e2e
CHROMIUM_PATH=/opt/microsoft/msedge/msedge npm run test:e2e
npm audit
```

The suite supplies `--defer-node3` to the secure web lab. This provisions the third identity and leaves enrollment to the UI. The regular lab still registers all three nodes. The test holds a request to exercise expiry and drops a response after a real commit. Interruption and restart tests deliberately stop this lab's coordinator.

For a separate visual comparison, use the same Playwright browser, OS and fonts each time. The login fixture serves the production bundle locally and supplies an anonymous session. It fixes locale, time zone, device scale and motion preference.

```bash
npm run test:visual -- --update-snapshots
# Inspect visual-baselines/linux before accepting the reference.
npm run test:visual
```

Generate references on a reviewed build once, then rebuild changes and run the comparison without updating. Store reviewed baselines outside Git if sharing between machines. This local check covers login at four sizes. Authenticated views use real records and manual screenshot review.
