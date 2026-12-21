# Cloud data

Cloud data is optional and provider-agnostic.

| Namespace | Contents |
| --- | --- |
| `saves/` | Game save snapshots |
| `achievements/` | Unlock state and timestamps |
| `playtime/` | Per-game playtime snapshots |
| `profile/` | Profile manifest and customization choices |

The manifest has a version, a device ID, an updated timestamp and a namespace. Merging is last-write-wins per namespace; save snapshots use their own conflict rules.

No Helix server is required for folder or WebDAV storage. OAuth providers talk to their own APIs directly.
