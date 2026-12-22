# Privacy

The public policy for the launcher, website, account and cloud connections is
[the Helix privacy policy](/privacy). This page is the short technical version.

## Local first

Your library, downloads, playtime, achievements and settings stay in the local database. Helix does not upload them unless you connect cloud storage or publish them.

## Account data

A Helix account stores a username and a password hash. Email is optional. The session token is sealed in the operating system's keychain.

## Community data

Posts, comments and votes are stored in Cloudflare D1. The Worker verifies Supabase tokens with the project's public JWKS; it does not need a service-role key.

## Profile visibility

Every profile field is private by default. You choose what is public. Disconnecting cloud storage keeps local data but removes the synced public copy.

## Tokens

Google Drive, OneDrive and Dropbox refresh tokens are sealed with `hydra-safe-storage`. They are never written in plain text.
