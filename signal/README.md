# starcon signaling server (Cloudflare Worker)

This is a free replacement for `matchbox_server`. It speaks the same wire
protocol, so the game's matchbox client connects to it unchanged. It runs
on Cloudflare's free Workers plan (Durable Objects with SQLite) and
needs no credit card.

- `wss://<worker>/<room>?next=N`: matchmaking and WebRTC signaling.
- `GET /turn`: short-lived Cloudflare TURN relay credentials. Only
  available if the TURN secrets are set; otherwise it returns 503 and the
  game falls back to its backup relay.
- `GET /`: health check.

## One-time setup

1. In the Cloudflare dashboard:
   - My Profile → API Tokens → Create Token, using the
     **Edit Cloudflare Workers** template.
   - Copy your **Account ID** from the Workers & Pages overview.
2. Optional, for the free TURN relay: Realtime → TURN Server → Create.
   Copy the **Key ID** and its **API token**.
3. In GitHub, go to repo → Settings → Secrets and variables → Actions →
   New repository secret, and add:
   - `CLOUDFLARE_API_TOKEN`
   - `CLOUDFLARE_ACCOUNT_ID`
   - optionally `TURN_KEY_ID` and `TURN_KEY_API_TOKEN`

Every push to the deploy branch then deploys the Worker and builds the
game pointing at it. The run summary shows the Worker URL.

## Local development

```sh
cd signal && npm install && npx wrangler dev   # ws://127.0.0.1:8787
```

Open the game with `?signal=ws://127.0.0.1:8787`. To run the two-browser
test against the Worker:
`node tools/netharness/run.mjs --signal=ws://127.0.0.1:8787`
