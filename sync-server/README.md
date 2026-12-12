# DejaView sync server

A Cloudflare Worker over a D1 database that keeps the app's sync records for Windows and Android,
which have no iCloud. It does what the engine's test cloud does (`src/sync/transport/mock.rs`):
records with change tags, a change log each device fetches from, one zone. The app's side is
`src/sync/transport/http.rs`.

## Deploy

1. A Cloudflare account (the free plan is enough).
2. An API token: Cloudflare dashboard ▸ My Profile ▸ API Tokens ▸ Create Token ▸ "Edit Cloudflare
   Workers" template, plus **Account ▸ D1 ▸ Edit**.
3. Repository secrets (Settings ▸ Secrets and variables ▸ Actions):
   - `CLOUDFLARE_API_TOKEN`: the token.
   - `CLOUDFLARE_ACCOUNT_ID`: shown on the dashboard's Workers & Pages page.
   - `SYNC_TOKEN`: any long random text; every device signs in with it.
4. Actions ▸ Sync server ▸ Run workflow. It creates the database the first time, applies
   `schema.sql`, deploys, and prints the address (`https://dejaview-sync.<subdomain>.workers.dev`).
5. In the app: Settings ▸ Sync ▸ Sync server: the address and `SYNC_TOKEN`, then Connect, then turn
   sync on. Do the same on the other device.

## Test

`node --test sync-server/test/server.test.mjs` runs the server over an in-memory SQLite.
