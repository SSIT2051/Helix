# EGM-lite checklist: Helix remaining work

- [x] Add a post-registration cloud recommendation modal (`crates/hydra-gpui/src/services/cloud_onboarding.rs`), install it in `main.rs`, render it in `shell.rs`, and open it only after `sign_up` in `pages/community.rs`.
- [x] Add a versioned user-data manifest with `achievements`, `playtime`, `profile` and `customization` namespaces (`crates/hydra-cloud-save/src/user_data.rs`), including conflict planning and manifest merge.
- [x] Add a profile customization contract with per-kind formats, size/dimension limits, safe file names, colors and import/export (`crates/hydra-core/src/profile_customization.rs`).
- [x] Add Discord Rich Presence payloads, validation and IPC framing (`crates/hydra-core/src/discord_presence.rs`).
- [x] Merge Hydra and Yamata feeds into `data/sources.json` with tests (`scripts/sync_sources.py`, `scripts/test_sync_sources.py`) and a two-day workflow (`.github/workflows/sync-sources.yml`).
- [x] Build the VitePress wiki and source catalogue (`helix-wiki/`) and restyle the community site (`helix-site/src/styles.css`).
- [x] Record the Dropbox consent-page check and the remaining token-exchange blocker (`docs/oauth/dropbox-verification.md`).
- [ ] Run a real Dropbox token exchange with a human account. Blocked: no credentials. `[⚠️ UNVERIFIED]`
- [ ] Render and persist profile customization in the GPUI profile page. Data contract is ready; UI is not.
- [ ] Connect the Discord IPC socket and trigger presence on game start/stop. Payload layer is ready; service is not.
- [ ] Run the GPUI test binary in CI with GTK/WebKit/FFmpeg development libraries. This container cannot link it. `[⏳ ACK]`
- [ ] Run a fresh-context Goldfish review. Blocked: no subagent tool in this harness.

---

### 🔍 Assumption Lifecycle Legend:
- `[⚠️ UNVERIFIED]`: Siloed external contract. Requires indisputable evidence to verify.
- `[⏳ ACK]`: Acknowledged assumption. Factual evidence unavailable; risk accepted and opaque-box empirical test strictly scheduled.
