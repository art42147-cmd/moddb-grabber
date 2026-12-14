# Stats server (optional)

A tiny Cloudflare Worker that counts how many installs have pinged in the last 7 days. It stores a random id and a timestamp, nothing else.

1. Create a free Cloudflare account and install Node.js.
2. In this folder: `npx wrangler login`
3. `npx wrangler d1 create moddb-grabber-stats`, then paste the printed `database_id` into `wrangler.toml`.
4. `npx wrangler d1 execute moddb-grabber-stats --remote --file=schema.sql`
5. `npx wrangler deploy`. It prints your Worker address (https://...workers.dev).
6. In `src/stats.rs`, set `SERVER_URL` to that address and `GITHUB_REPO` to `owner/name`, then rebuild.

Anyone can send fake pings, so treat the number as a rough guide, not an exact count.
