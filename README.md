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

Helix data lives in `~/.config/helix-native` and its database is `helix-db`, separate from Hydra's. Windows users can use the zip from the Build workflow, or build with the instructions in [docs/development.md](docs/development.md). There are no official macOS packages yet, so macOS builds from source.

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
- No subscription, no Helix server and no account required
- Bring your own Google Drive, Dropbox, OneDrive, S3, Nextcloud, Synology or NAS

### Social

- Have a nice profile that shows what you are playing to your friends, with visibility controls
- Add friends by friend code and chat with them without leaving the launcher
- Capture screenshots with a hotkey or your gamepad, then share them on your profile
- Climb the leaderboards for playtime, achievements, sessions and more

### Everything else

- Big Picture mode for controller-first play on the TV or a handheld
- Decky Loader plugin for Steam Deck
- Run Windows games on Linux through Proton and UMU, with per-game Proton versions, Wine prefixes, Winetricks, GameMode and MangoHud
- Custom themes with a built-in editor and a theme store
- Available in more than 30 languages

## Cloud saves

Helix has no cloud subscription. Open **Settings -> Cloud Save** and pick where your saves go:

- **Local folder or mounted drive** - a folder on this PC, an external drive or a network share.
- **WebDAV** - Nextcloud, ownCloud, Synology, a VPS or a NAS. Use an app password, not your main account password.
- **Google Drive, OneDrive, Dropbox** - pick the provider and press **Connect in browser**. Helix opens the provider's sign-in page and stores the token in its own rclone config. The packaged builds include [rclone](https://rclone.org/); source builds download the pinned official build automatically, so there is nothing to install by hand.
- **Other cloud** - S3, SFTP and [many more](https://rclone.org/). Run `rclone config` once, then enter the remote name and an optional folder.

The launcher talks to that storage directly. There is no Helix server in the middle, and saves stay in a folder you can back up, move or delete yourself. The **Test connection** button checks the provider before you rely on it.

WebDAV passwords are sealed with the operating system's keyring through `hydra-safe-storage`; they are never written in plain text. Google Drive, OneDrive and Dropbox tokens stay in Helix's own rclone config (`~/.config/helix-native/rclone.conf` on Linux), not in a Helix account.

Helix works without an account. A local profile covers the library, downloads and cloud saves. Signing in is optional and only needed for community features such as reviews, friends and leaderboards.

## Download sources

Open **Settings -> Sources** and paste a site root, a source JSON feed, or a page that links directly to supported downloads. Helix fetches and indexes it **on this device**; the URL is not sent to a Helix server for matching.

A site root is crawled across the same domain, using `sitemap.xml` when the site has one, respecting `robots.txt` by default and staying within a bounded page budget. The download links it finds become one local source. Use the **Index the whole site** checkbox for a catalogue URL that is not the domain root. The source card has **Export JSON** if you want the generated feed as a file.

The crawler picks a resource profile from the CPU count: one worker on low-end machines, up to four on a desktop. **Low-power indexing** forces the light profile. Requests are spaced with jitter, responses over the profile's body limit are skipped, and `429`/`503` responses back off before retrying. **Ignore robots.txt** is an opt-in for sites you own. Local sources refresh weekly in the background at startup (and when Settings is opened); **Sync** forces a refresh now.

If a site advertises its Hydra source JSON with a `link rel="alternate" type="application/json"` or a `.json` link, Helix indexes that feed directly instead of crawling.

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

### Accounts and privacy

There is no paid account and no Helix subscription. The launcher reads its auth and API endpoints from `MAIN_VITE_AUTH_URL` and `MAIN_VITE_API_URL` at runtime, so an operator can point them at a self-hosted backend (for example Supabase Auth, Authentik or Keycloak behind a small adapter) instead of a Hydra server. Cloud saves never touch that backend.

Analytics are off unless the build sets `HYDRA_POSTHOG_TOKEN` and `HYDRA_ANALYTICS_CONFIG_URL`. Builds from this repository leave both empty.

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
