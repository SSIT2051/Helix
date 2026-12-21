# Helix: sign-in, cloud data, profiles and sources

> **BLUF:** The remaining work splits into one product flow (sign in, then optionally connect storage), two data contracts (user data and profile customization), one integration contract (Discord presence), and one catalogue pipeline (Hydra + Yamata). This document records the decisions, the implemented pieces, and what still needs a real account or a UI pass.

## Context

Helix is a local-first fork of Hydra. The launcher is Rust and GPUI; the community site is React and Vite; the docs should be Vue/VitePress. The work must not add a paywall, must keep local use complete, and must not ship Discord Shop assets or ask for a Discord token.

## Goals

1. Replace the direct Hydra sign-in webview with a chooser: Helix, Hydra, or local.
2. After a new Helix account, recommend a cloud provider without requiring one.
3. Store achievements, playtime and profile data in the same provider as saves.
4. Let users customize a profile and import/export their own assets.
5. Publish one Hydra + Yamata source catalogue on a two-day schedule.
6. Redesign the site and wiki in a Vitest-like light theme.
7. Add optional Discord Rich Presence through validated IPC payloads.

## Non-goals

- A paid Helix cloud tier or storage quota.
- Automated consent on a user's behalf.
- Redistributing Discord Shop artwork.
- A universal JavaScript scraper for every source site.

## Decisions

### Sign-in and onboarding

- The chooser is a modal entity (`services/auth_choice.rs`) rendered over the main shell. It already offers Helix, Hydra and local.
- The post-registration recommendation is a separate modal (`services/cloud_onboarding.rs`). It opens only after `sign_up`, not after `sign_in`, and only once (`cloudOnboardingSeen`).
- Both "Use Dropbox" and "Choose another provider" navigate to `/settings?tab=cloud_save`. The recommendation never configures a provider by itself.
- Skipping writes the preference and keeps local mode.

### User data

- Namespaces: `achievements`, `playtime`, `profile`, `customization`; saves stay in the existing snapshot engine.
- `UserDataManifest` has `version`, `deviceId`, `updatedAt` and a map of namespace state (`hash`, `size`, `updatedAt`, `deviceId`).
- `plan_sync` compares timestamps. Equal timestamps with different hashes become `Conflict`, not a silent overwrite.
- `merge_manifests` keeps the newest namespace and is safe to use after a resolved conflict.
- The layout is `helix/user-data/<namespace>/data.json` and `helix/user-data/manifest.json`.

### Profile customization

- Kinds: avatar, banner, decoration, effect, nameplate, border, widget, theme.
- Formats are allowlisted per kind; avatars must be square, banners must be 680×240, effects are capped at 15 seconds and 20 MB.
- File names reject separators, `..` and control characters.
- Import/export is a versioned JSON manifest with a file manifest. Assets are user-supplied or licensed; none are bundled.
- `AssetSource` records whether an asset is user-imported, licensed or built in.

### Discord presence

- The user supplies a public application id. No bot token and no Discord password.
- `activity()` builds `SET_ACTIVITY`; `frame()` and `parse_frame()` implement Discord's little-endian IPC framing.
- Only `https://` join URLs become buttons; text is capped at Discord's limits.

### Sources

- The Hydra host blocks direct requests, so the merger reads Yamata's mirror map: original feed URL to mirror URL.
- The merger normalizes scheme/host/trailing slash, merges origins and tags, and sorts by title.
- The catalogue is `data/sources.json`, refreshed by `.github/workflows/sync-sources.yml` every two days.
- The launcher and the docs site both read the same file.

### Site

- `helix-wiki/` is VitePress: home, guide, wiki, source catalogue and community link.
- `helix-site/` keeps the dynamic forum and account pages, restyled to the same palette.
- The docs link is configurable with `VITE_DOCS_URL`.

## Implemented in this pass

- `crates/hydra-cloud-save/src/user_data.rs` with 5 tests.
- `crates/hydra-core/src/profile_customization.rs` with 7 tests.
- `crates/hydra-core/src/discord_presence.rs` with 7 tests.
- `crates/hydra-gpui/src/services/cloud_onboarding.rs`, installed in `main.rs`, rendered in `shell.rs`, opened after `sign_up`.
- `scripts/sync_sources.py` + `scripts/test_sync_sources.py` (7 tests) and 42 merged sources.
- `.github/workflows/sync-sources.yml`.
- `helix-wiki/` VitePress build (18 pages) and restyled `helix-site/` (typecheck + Vite build green).
- Dropbox consent page verified with the built-in app key; screenshot in `docs/oauth/dropbox-consent.png`.

## Risks and open work

- **Dropbox token exchange is unverified.** The consent page is configured, but no human account approved it. This is an external blocker. `[⚠️ UNVERIFIED]`
- **GPUI tests do not link in this container.** `cargo check -p hydra-gpui` passes; the test binary needs GTK/WebKit/FFmpeg development libraries. Run the tests in CI. `[⏳ ACK]`
- **Profile customization has a data model, not a renderer.** The profile page still needs a customize screen, asset storage and a preview.
- **Discord presence has payloads, not a socket loop.** The launcher still needs a service that connects to the Discord IPC socket and reacts to game start/stop.
- **The onboarding modal only renders in the main shell.** Big Picture should get the same recommendation or defer it to the main window.
- **The source catalogue trusts Yamata's mirror map.** A stale mirror is possible; `--check` records status but is not in the scheduled run.

## Test plan

- `cargo test -p hydra-cloud-save` (18 passed).
- `cargo test -p hydra-core profile_customization` (7 passed).
- `cargo test -p hydra-core discord_presence` (7 passed).
- `cargo check -p hydra-gpui` (passes; warnings only).
- `python3 -m unittest discover -s scripts -p 'test_*.py'` (7 passed).
- `cd helix-wiki && npm run build` (passes).
- `cd helix-site && npm run build` (passes).
- Real Dropbox consent: blocked on a human account.

## Goldfish review status

The Elephant-Goldfish skill was invoked. The upstream bundle was fetched from `google/elephant-goldfish-model` and the `egm-lite` protocol was read. A true Goldfish review needs a fresh-context reviewer subagent; this harness exposes no `task`/subagent tool, so the review was not run. The checklist is in `docs/design/egm-lite-checklist.md`. Do not treat this document as reviewed.
