# Dropbox OAuth verification

Date: 2026-12-21

## What was verified

- App key: `sn6k69b5m144u7e` (public, PKCE, no app secret).
- Redirect URI: `http://localhost:53684/oauth2callback`.
- Scopes: `files.content.read files.content.write files.metadata.read account_info.read`.
- Authorization URL: `https://www.dropbox.com/oauth2/authorize` with `token_access_type=offline`.

Dropbox accepted the configuration and rendered:

> Log in or sign up to Dropbox to link with Helix Launcher

There was no `invalid_client`, `invalid_redirect_uri` or scope error. The app icon
and name come from the registered Dropbox app.

![Dropbox consent page](./dropbox-consent.png)

## What still needs a real user

The browser session has no Dropbox account, so consent and the authorization-code
exchange were not completed. A full end-to-end check needs a real user or team
account:

```sh
cargo run -p hydra-cloud-save --example dropbox_auth
```

On a machine with a browser:

1. Sign in to Dropbox.
2. Approve the requested app-folder scopes.
3. Confirm the example prints `OAuth succeeded` and an account id.
4. Confirm `files/list_folder` returns the app folder.

The example prints no access or refresh token. Until this runs with a real
account, production should treat the token exchange as unverified even though
the consent page is configured correctly.
