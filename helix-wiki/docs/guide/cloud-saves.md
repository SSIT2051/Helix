# Cloud saves and data

Helix has no cloud subscription. Pick where your data goes:

- **Local folder or mounted drive** — a folder on this PC, an external drive or a network share.
- **WebDAV** — Nextcloud, ownCloud, Synology, a VPS or a NAS. Use an app password.
- **Google Drive, OneDrive, Dropbox** — connect with the provider's own OAuth page. Helix stores only the refresh token, sealed by the OS keychain.

## What is stored

Cloud storage is organized by namespace:

```text
helix/
  saves/<game>/
  achievements/<game>.json
  playtime/<game>.json
  profile/manifest.json
  profile/customization.json
```

The launcher reads and writes these files directly. No Helix server sits in the middle.

## Google Drive

Google Drive uses OAuth 2.0 with the
`https://www.googleapis.com/auth/drive.file` scope. Helix can see and manage
only files it creates, or files you explicitly open with Helix. It cannot read
the rest of your Drive. The refresh token is sealed by the operating system's
credential store. You can revoke access from your Google Account permissions
page or by disconnecting Google Drive in Helix settings.

## Dropbox

Dropbox uses Helix's built-in public OAuth app with PKCE. You do not paste a client ID or secret.

Required redirect URI:

```text
http://localhost:53684/oauth2callback
```

Scopes: `files.content.read`, `files.content.write`, `files.metadata.read`, `account_info.read`.

## Privacy

- The local folder and WebDAV providers never touch Helix infrastructure.
- Google Drive uses `drive.file`, so Helix only sees files it creates.
- OneDrive uses `Files.ReadWrite.AppFolder`.
- Dropbox writes inside the app folder.
- Profile data is uploaded only when cloud storage is connected and visibility is enabled.

Read the full [privacy policy](/privacy) for retention, deletion and the Google
API Limited Use disclosure.
