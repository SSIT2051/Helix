# Profile customization

Helix supports Discord-style profile customization without redistributing Discord's paid assets.

## Layers

| Layer | Formats | Notes |
| --- | --- | --- |
| Avatar | `.png`, `.jpg`, `.webp`, `.gif` | Square; animated GIF and WebP supported. |
| Banner | `.png`, `.jpg`, `.webp`, `.gif` | 680×240 aspect ratio. |
| Avatar decoration | APNG, animated WebP | Transparent ring over the avatar. |
| Profile effect | APNG, WebM | Intro and loop layers over the card. |
| Nameplate | WebM, MP4, PNG | Loops behind the display name. |
| Border / widget | PNG, WebP, CSS gradient | Outer card frame and accent theme. |

## Import and export

Use **Profile → Customize → Import**. Helix validates the file type, dimensions, duration and size before storing it. Export writes a portable JSON manifest plus the referenced media files.

## Asset policy

Helix ships no scraped Discord Shop assets. You can import files you own or have permission to use. Licensed packs can be installed from a folder or a manifest. This keeps the project clear of asset redistribution and account risks.

## Discord presence

Presence is optional. Add a Discord application client ID in **Settings → Integrations → Discord presence**. Helix sends the current game name, elapsed time and a join link through Discord RPC. It never asks for your Discord password or token.
