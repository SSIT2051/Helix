# Download sources

Helix uses one united catalogue built from two community indexes:

- **Hydra sources** — the Hydra community feeds, reached through Yamata's mirror when the original host is blocked.
- **Yamata sources** — the Yamata Launcher catalogue, including ROM and archive collections.

The merger runs every two days in GitHub Actions. It deduplicates by normalized URL, merges origins and tags, and writes [`data/sources.json`](https://github.com/SSIT2051/Helix/blob/main/data/sources.json).

## Browse

The [united source catalogue](/sources) lists every source with its origin and feed link.

## Add a source

Open **Settings → Download sources → Add source** and paste a feed or index URL. A site can also publish:

- `/.well-known/helix-source.json`
- `<link rel="helix-source" href="...">`
- `<script id="helix-source" type="application/json">...</script>`

Respect each site's terms and `robots.txt`.
