# Accounts and profiles

A Helix account is a username and password. Email is optional. The session token is sealed with the operating system's keychain.

## Profile visibility

Your profile is private by default. You choose what is public:

- display name, avatar and banner
- achievements and completion percentage
- playtime and recently played games
- library and screenshots
- reviews, comments and souvenirs

Local data stays local until you connect cloud storage and publish a profile. Without cloud storage you still keep local achievements and saves; they simply cannot appear on another device or on the public profile.

## Profile data that syncs

When cloud storage is connected, Helix can sync:

- a profile manifest (display name, bio, links, avatar and banner references)
- achievement snapshots and unlock timestamps
- playtime snapshots per game
- customization choices (decoration, effect, nameplate, border, theme)
- settings needed to render the profile consistently

Save files use their own snapshot format and are not mixed with profile data.

## Menu

The profile menu in the launcher is the control center:

- **Profile** — view your public card
- **Customize** — avatar, banner, decorations, effects, nameplates, borders and themes
- **Achievements** — completion, recent unlocks and game progress
- **Settings** — privacy, visibility, account and data export
- **Integrations** — cloud storage, Discord presence and connected services

## Export and delete

Export writes a JSON file with your profile settings and a copy of the cloud manifest. Deleting the account removes the community identity; local saves and local profile data remain on your machine unless you delete them too.
