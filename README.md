<div align="center">

<img src="resources/icon.png" width="144"/>

  <h1 align="center">Helix</h1>

  <p align="center">
    <strong>Helix is a free, open game launcher for your whole library, from PC games to the classics. Cloud saves use storage you own.</strong>
  </p>

  <p align="center">
    Helix is a fork of <a href="https://github.com/hydralauncher/hydra">Hydra</a>. It keeps the launcher and removes the cloud paywall: saves go to a folder, WebDAV, Google Drive, OneDrive, Dropbox or another remote that you control.
  </p>

![Helix Launcher Home Page](docs/screenshot.png)

</div>

## Download

Linux, one command:

```sh
curl -fsSL https://raw.githubusercontent.com/SSIT2051/Helix/main/install.sh | sh
```

The installer uses a GitHub release asset, then the newest successful CI build artifact (when `gh auth login` is set), then builds from source. It installs the binary as `helix` in `~/.local/bin`, with a `helix.desktop` entry, so an existing Hydra install keeps its own binary, data folder and `hydralauncher://` handler. The AppImage runs through FUSE when available and extracts itself otherwise.

An existing install is only replaced when a release asset or artifact is available. To install the newest successful CI build from `main` instead of the latest release (needs `gh auth login`):

```sh
curl -fsSL https://raw.githubusercontent.com/SSIT2051/Helix/main/install.sh | HELIX_FROM_ARTIFACT=1 sh
```

To build the current `main` branch instead of waiting for a release:

```sh
curl -fsSL https://raw.githubusercontent.com/SSIT2051/Helix/main/install.sh | HELIX_FROM_SOURCE=1 sh
```

| Platform | Package | Install |
|---|---|---|
| Linux | `.AppImage` | `chmod +x Helix-*.AppImage && ./Helix-*.AppImage` |
| Debian / Ubuntu | `.deb` | `sudo apt install ./Helix-*.deb` |
| Fedora / RHEL | `.rpm` | `sudo dnf install ./Helix-*.rpm` |
| Windows | `.zip` | extract `Helix-*-windows-x64.zip` and run `Helix.exe` |
| macOS 13+ (Apple silicon / Intel) | `.dmg` | open `Helix-*-macos-*.dmg` and drag Helix to Applications |

Helix data lives in `~/.config/helix-native` and its database is `helix-db`, separate from Hydra's. Windows users can use the zip from the Build workflow, or build with the instructions in [docs/development.md](docs/development.md). macOS dmg builds are produced by the Build workflow for both arm64 and x86_64; they are ad-hoc signed unless `CODESIGN_IDENTITY` and `NOTARY_PROFILE` are set.

## Website

- Main site and documentation: <https://helix-launcher.pages.dev/>
- Community: <https://helix-community.pages.dev/community>
- Privacy policy: <https://helix-launcher.pages.dev/privacy>
- Terms of service: <https://helix-launcher.pages.dev/terms>

The main site is built with [VitePress](https://vitepress.dev/) from `helix-wiki/`.

## Features

### Library

- Add games you own, or any executable as a custom game, and organize them with collections, favorites and pins
- Import your Steam library, playtime and achievements by connecting your Steam account
- Link your Epic Games account to import, install and launch your Epic library
- Scan your drives for games that are already installed
- Track playtime for everything you launch through Helix
- Customize covers, heroes, logos and icons, or pick artwork from SteamGridDB
- Create desktop and Steam shortcuts for any game

### Catalogue

- Navigate through a rich catalogue with a powerful suggestion algorithm
- Discover new games that you haven't played before
- Read and write reviews, unlocked once you have played a game for a while
- See ProtonDB ratings on Linux before you install

### Downloads

- Built-in download manager with a queue, pause and resume, seeding control and automatic extraction
- Debrid service support for faster downloads

### Helix Classics

- Point Helix at your ROM folders and get a matched library with covers, metadata and one-click play
- Works with DuckStation, PCSX2, RPCS3, shadPS4, PPSSPP, Dolphin and RetroArch, and can find or install them for you
- Recomps: install community recompiled classics that run natively on PC, then point Helix to your ROM and play

### Achievements

- Unlock achievements with in-game notifications and a custom unlock sound
- Steam and Epic achievements merged into a single list per game
- RetroAchievements integration for classic games, plus trophy tracking in RPCS3 and shadPS4

### Cloud Saves (your storage)

- Save your game progress to a folder, WebDAV, Google Drive, OneDrive or Dropbox that you control, with automatic sync and conflict resolution
- Cloud saves for emulator games, memory cards included
- No subscription and no paywall
- Bring your own Google Drive, Dropbox, OneDrive, Nextcloud, Synology or NAS

### Social

- Have a nice profile that shows what you are playing to your friends, with visibility controls
- Add friends by friend code and chat with them without leaving the launcher
- Capture screenshots with a hotkey or your gamepad, then share them on your profile
- Climb the leaderboards for playtime, achievements, sessions and more
- Customize the profile with an avatar, banner, decoration, effect, nameplate, border, widget, theme and colors; import files you own or install a licensed pack, and export a portable manifest

### Everything else

- Big Picture mode for controller-first play on the TV or a handheld
- Decky Loader plugin for Steam Deck
- Run Windows games on Linux through Proton and UMU, with per-game Proton versions, Wine prefixes, Winetricks, GameMode and MangoHud
- Custom themes with a built-in editor and a theme store, plus the bundled Helix red brand theme
- Optional Discord Rich Presence built from a public application id, with validated IPC payloads and no account token
- A sign-in chooser that offers Helix, Hydra or a local profile, plus a post-registration cloud recommendation
- Available in more than 30 languages
- A VitePress wiki and a community forum that share the Helix account

## Cloud saves

Helix has no cloud subscription. Open **Settings -> Cloud Save** and pick where your saves go:

- **Local folder or mounted drive** - a folder on this PC, an external drive or a network share.
- **WebDAV** - Nextcloud, ownCloud, Synology, a VPS or a NAS. Use an app password, not your main account password.
- **Google Drive, OneDrive, Dropbox** - pick the provider and press **Connect in browser**. Helix opens the provider's own OAuth page, receives the result on `127.0.0.1`/`localhost`, and stores only the refresh token. No rclone or helper binary is involved.

Google Drive and Dropbox are read and written directly by the launcher through [OpenDAL](https://opendal.apache.org/); OneDrive uses Microsoft Graph's app folder. No Helix server sits in the middle. Each provider only sees the folder Helix creates: Google Drive's `drive.file` scope, OneDrive's `Files.ReadWrite.AppFolder` scope and Dropbox's app folder. Saves stay in a folder you can back up, move or delete yourself. The **Test connection** button checks the provider before you rely on it.

WebDAV passwords and OAuth refresh tokens are sealed with the operating system's keyring through `hydra-safe-storage`; they are never written in plain text. Google Drive, OneDrive and Dropbox tokens stay in Helix's own database, never in a Helix account.

Helix works without an account. A local profile covers the library, downloads and local/WebDAV/native cloud saves. Signing in is optional and only needed for community features such as reviews, friends and leaderboards.

### OAuth app credentials

Google, Microsoft and Dropbox require each application to register its own OAuth client. A release build can embed the IDs at compile time, or you can paste them in **Settings -> Cloud Save**:

| Provider | Variables | Redirect URI |
| --- | --- | --- |
| Google Drive | `HELIX_GOOGLE_CLIENT_ID`, `HELIX_GOOGLE_CLIENT_SECRET` | `http://127.0.0.1:53682/oauth2callback` |
| OneDrive | `HELIX_ONEDRIVE_CLIENT_ID`, `HELIX_ONEDRIVE_CLIENT_SECRET` | `http://localhost:53683/oauth2callback` |
| Dropbox | `HELIX_DROPBOX_APP_KEY` (optional; a built-in public app key is used by default) | `http://localhost:53684/oauth2callback` |

Register a desktop/native app for Google and a public client with the redirect URI above for Microsoft and Dropbox. The client ID is public; the secret is optional for PKCE public clients but required by some Google client types. Dropbox uses the built-in public client and PKCE, so its client ID and secret fields are hidden. Set `HELIX_DROPBOX_APP_KEY` to use a different Dropbox app. If a build has no embedded credentials for Google or OneDrive, the Connect button uses the fields on the Cloud Save page.

To exercise the real Dropbox consent flow and prove the token works, run:

```sh
cargo run -p hydra-cloud-save --example dropbox_auth
```

It opens the Dropbox consent page, reads the authenticated account, lists the app folder, and prints no access or refresh token. Use the same flow once in **Settings -> Cloud Save -> Dropbox -> Connect** for the production review.


## Achievements, playtime and profile data

Saves use the snapshot engine. Achievements, playtime and profile data use a versioned manifest under `helix/user-data/` in the same provider:

```text
helix/user-data/manifest.json
helix/user-data/achievements/data.json
helix/user-data/playtime/data.json
helix/user-data/profile/data.json
helix/user-data/customization/data.json
```

Each namespace carries a hash, size, timestamp and device id. `plan_sync` chooses upload, download, unchanged or conflict per namespace; timestamps win, and an equal timestamp with different bytes is reported as a conflict instead of overwriting silently. The module is `crates/hydra-cloud-save/src/user_data.rs`. It is provider-agnostic, so a folder, WebDAV, Google Drive, OneDrive and Dropbox store the same layout.

Profile data is opt-in. A local profile keeps working without any provider; connecting storage is what makes it available on another device or the public profile.

## Download sources

Open **Settings -> Download sources** and paste a site root, a source JSON feed, or a page that links directly to supported downloads. Helix fetches and indexes it **on this device**; the URL is not sent to a Helix server for matching. Only add sites you own or have permission to index.

A site root is crawled across the same domain, using `sitemap.xml` when the site has one, respecting `robots.txt` by default and staying within a bounded page budget. The crawler reads static HTML; a site that renders its links only with JavaScript should publish a feed instead. The download links it finds become one local source. A site can also publish a ready-made feed at `/.well-known/helix-source.json`, advertise it with `<link rel="helix-source" href="/helix-source.json">`, or embed it as `<script id="helix-source" type="application/json">…</script>`; Helix picks that up before crawling. Use the **Index the whole site** checkbox for a catalogue URL that is not the domain root. The source card has **Export JSON** if you want the generated feed as a file.

The crawler picks a resource profile from the CPU count: one worker on low-end machines, up to four on a desktop. **Low-power indexing** forces the light profile. Requests are spaced with jitter, responses over the profile's body limit are skipped, and `429`/`503` responses back off before retrying. **Ignore robots.txt** is an opt-in for sites you own. Local sources refresh daily in the background at startup (and when Settings is opened); **Sync** forces a refresh now.

If a site advertises its Helix source JSON with a `link rel="alternate" type="application/json"` or a `.json` link, Helix indexes that feed directly instead of crawling.

A source feed is the same public JSON format the community already uses:

```json
{
  "name": "My source",
  "downloads": [
    {
      "title": "Game Name",
      "fileSize": "6.98 GB",
      "uris": ["magnet:?xt=urn:btih:..."],
      "uploadDate": "2026-12-17T00:00:00.000Z"
    }
  ]
}
```

The local indexer keeps the links the launcher can download and matches a download's title to the game title. Besides the dedicated hosters (Gofile, PixelDrain, Datanodes, Mediafire, VikingFile, FuckingFast, Rootz, FileKeeper), Helix has a **Direct link** downloader for any plain HTTP file URL and a generic page resolver for simple hosters such as Buzzheavier and Dropbox. Sites that hide links behind JavaScript, captchas or a login still need a small adapter that emits this JSON feed; no single scraper can read every site.

### United Hydra + Yamata catalogue

`scripts/sync_sources.py` merges the Hydra community feeds (through the Yamata mirror map) with the Yamata Launcher index into [`data/sources.json`](data/sources.json). It normalizes URLs, deduplicates by feed URL, merges origins and tags, and sorts the result. The GitHub Actions workflow `.github/workflows/sync-sources.yml` runs the merger every two days and commits the changed catalogue; the launcher and the VitePress sources page read the same file. Run it locally with:

```sh
python3 scripts/sync_sources.py --out data/sources.json
python3 -m unittest discover -s scripts -p 'test_*.py'
```

The Hydra host itself returns `403`, so the catalogue uses the mirror URLs Yamata publishes rather than calling `hydralinks.cloud` directly.

### Accounts and privacy

There is no paid account and no Helix subscription. The launcher reads its auth and API endpoints from `MAIN_VITE_AUTH_URL` and `MAIN_VITE_API_URL` at runtime, so an operator can point them at a self-hosted backend (for example Supabase Auth, Authentik or Keycloak behind a small adapter) instead of a Hydra server. Cloud saves never touch that backend.

Analytics are off unless the build sets `HYDRA_POSTHOG_TOKEN` and `HYDRA_ANALYTICS_CONFIG_URL`. Builds from this repository leave both empty.

## Documentation site

`helix-wiki/` is a VitePress site with a light canvas, lime/yellow accents, a wiki, a guide and a searchable united source catalogue. The community site in `helix-site/` uses the same palette and links to the docs.

```sh
cd helix-wiki
npm ci
npm run build
```

The build refreshes `docs/public/sources.json` from the united source script before VitePress renders. `npm run dev` uses the last written catalogue.

## Build from source and contributing

Please refer to [docs/development.md](docs/development.md).

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Contributors

Upstream contributors:

<a href="https://github.com/hydralauncher/hydra/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=hydralauncher/hydra" />
</a>

## License

Helix is a fork of Hydra, licensed under the [Apache License 2.0 with the Commons Clause](LICENSE): you may use, change and share it, but you may not sell it. Versions published before this license change stay under the MIT License. Some bundled components keep their own licenses; [NOTICE](NOTICE) lists them.
