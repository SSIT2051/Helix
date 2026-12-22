---
layout: home

hero:
  name: Helix
  text: The local-first game launcher
  tagline: Free, open, and yours. Your library, saves, achievements and playtime stay on your machine unless you choose to sync them.
  image:
    src: /icon.png
    alt: Helix
  actions:
    - theme: brand
      text: Get started
      link: /guide/getting-started
    - theme: alt
      text: Browse sources
      link: /sources
    - theme: alt
      text: Community
      link: https://helix-community.pages.dev/community

features:
  - icon: 🎮
    title: One library
    details: Hydra and Yamata sources live in one catalogue, refreshed every two days and validated before it ships.
  - icon: ☁️
    title: Your cloud, your rules
    details: Local folder, WebDAV, Google Drive, OneDrive or Dropbox. No Helix paywall and no mandatory account.
  - icon: 🏆
    title: Profiles that travel
    details: When you connect storage, achievements, playtime and profile settings sync with your saves.
  - icon: 🎨
    title: Make it yours
    details: Avatar, banner and decoration images, colors, and a portable manifest with safe import and export. Files stay on your machine or in your own cloud storage.
  - icon: 🔐
    title: Local by default
    details: The launcher works without an account. Tokens stay in the OS keychain and profile visibility is opt-in.
  - icon: 🧩
    title: Open and forkable
    details: Rust and GPUI in the launcher, VitePress for this site, and Cloudflare for the community.
---

## What Helix is

Helix is a free, open fork of Hydra Launcher. It keeps the parts that make a launcher useful and removes the parts that hold your library, saves or profile behind a subscription.

- The launcher runs locally on Windows and Linux.
- A Helix account is optional. It unlocks community, leaderboards and optional cloud sync.
- Cloud storage is bring-your-own: a folder, WebDAV, Google Drive, OneDrive or Dropbox.
- Your public profile only shows what you choose to publish.

## Install

Linux, one command. No GitHub login and no local build:

```sh
curl -fsSL https://raw.githubusercontent.com/SSIT2051/Helix/main/install.sh | sh
```

## Start here

- [Install Helix](/wiki/install)
- [Connect cloud storage](/guide/cloud-saves)
- [Browse the united source catalogue](/sources)
- [Read the privacy policy](/privacy)
- [Read the terms of service](/terms)
