# Cinder Report Worker (Cloudflare Workers → Telegram)

Receives confirmed `0%`-predicted unexpected combat outcome reports from Cinder and forwards a compact HTML summary + the full serialized `Combat` `.json` snapshot to your Telegram bot chat.

## Features

- Zero runtime npm dependencies (`src/index.js` uses built-in Web Crypto, `FormData`, `Blob`, `fetch`, and `caches.default`)
- Keeps your `TELEGRAM_BOT_TOKEN` and `TELEGRAM_CHAT_ID` strictly server-side in Cloudflare Worker Secrets
- Enforces body size limit (`MAX_BODY_BYTES`, default 512 KB), per-IP hourly rate limit (`RATE_LIMIT_PER_HOUR`, default 15/hr), optional shared `X-Cinder-Token`, and 24-hour payload deduplication

## 1. Create a Telegram Bot & Find Your Chat ID

1. Open [@BotFather](https://t.me/BotFather) in Telegram, run `/newbot`, and save the `TELEGRAM_BOT_TOKEN`.
2. Send any message (e.g. `/start`) to your new bot, or add it to a private channel/group.
3. Open `https://api.telegram.org/bot<YOUR_BOT_TOKEN>/getUpdates` in your browser and copy the numeric `"chat":{"id": ...}` value as `TELEGRAM_CHAT_ID`.

## 2. Configure Secrets & Deploy

From `tools/cinder-report-worker/`:

```powershell
npx wrangler login
npx wrangler secret put TELEGRAM_BOT_TOKEN
npx wrangler secret put TELEGRAM_CHAT_ID
# Optional: restrict requests with a shared X-Cinder-Token header
# npx wrangler secret put REPORT_TOKEN
npx wrangler deploy
```

Wrangler prints your Worker URL, e.g. `https://cinder-report-worker.<subdomain>.workers.dev`.

## 3. Connect Cinder

1. Open **Cinder → Settings → Unexpected outcomes**.
2. Paste `https://cinder-report-worker.<subdomain>.workers.dev/report`.
3. Click **Test** — you should receive `✅ Cinder report relay test OK` in Telegram.
4. Check **Auto-report 0% mismatches**.

*(For public builds, you can also bake in the default URL and optional token at compile time with `CINDER_REPORT_URL` and `CINDER_REPORT_TOKEN` environment variables.)*

## Local Test

```powershell
node --test test/worker.test.js
```
