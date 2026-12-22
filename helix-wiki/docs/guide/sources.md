# Download sources

Helix uses one united catalogue built from two community indexes:

- **Hydra sources** — the Hydra community feeds, reached through Yamata's mirror when the original host is blocked.
- **Yamata sources** — the Yamata Launcher catalogue, including ROM and archive collections.

The merger runs every two days in GitHub Actions. It deduplicates by normalized URL, merges origins and tags, and writes [`data/sources.json`](https://github.com/SSIT2051/Helix/blob/main/data/sources.json).

## Browse

The [united source catalogue](/sources) lists every source with its origin and feed link.

In the launcher, open **Sources** and choose **Add all sources** to index the
whole Hydra list at once, or add one row. Yamata sources have their own tab and
their own add-all button.

## Add a source

Open **Settings → Download sources → Add source** and paste a feed or index URL. A site can also publish:

- `/.well-known/helix-source.json`
- `<link rel="helix-source" href="...">`
- `<script id="helix-source" type="application/json">...</script>`

### Build with AI

If a site has no feed and its links are rendered by JavaScript, choose **Build
with AI**. Enter the site URL, pick a provider preset (OpenAI, OpenRouter,
Groq, Gemini or a local OpenAI-compatible server), then paste an API key. The
builder reads the page, proposes a small declarative adapter, and stores the
downloads locally. Review the proposed adapter before you keep the source.

The key is sealed with the OS credential store and is used only for source
building. The launcher does not run arbitrary scripts from a site.

Respect each site's terms and `robots.txt`.
