# Privacy policy

**Effective date:** 22 December 2026

Helix Launcher is an open-source game launcher. This policy explains what the
launcher, the Helix website and the optional Helix account store, and what they
do not store. The short version: the launcher is local-first, cloud storage is
optional and bring-your-own, and Helix does not sell personal data.

## Who we are

Helix Launcher is maintained by the Helix contributors. For privacy questions,
data requests or account deletion, contact
[pns2051gaimer@gmail.com](mailto:pns2051gaimer@gmail.com).

## Data that stays on your device

The launcher keeps your library, download history, playtime, achievements,
settings and local save files in a local database and on your disk. This data
is not uploaded to Helix unless you explicitly connect a cloud provider or
publish a profile field.

## Optional Helix account

A Helix account is optional. When you create one, Helix stores:

- your username and a password hash;
- an optional email address;
- your public profile fields, but only the fields you choose to publish;
- community posts, comments and votes you create.

The session token is stored in your operating system's credential store. The
community service is hosted on Cloudflare and uses a database to serve posts,
comments and votes.

## Cloud storage you connect

Helix supports a local folder, WebDAV, Google Drive, OneDrive and Dropbox. When
you connect Google Drive, OneDrive or Dropbox, the provider's own consent screen
asks you to authorize Helix. Helix stores the resulting refresh token encrypted
with the operating system's credential store. It does not receive your provider
password.

Helix reads and writes only the files it needs for the feature you enabled:

- **Google Drive** uses the `drive.file` scope. Helix can see and manage only
  files that Helix creates or that you explicitly open with Helix.
- **OneDrive** uses the `Files.ReadWrite.AppFolder` scope and writes inside the
  app's dedicated folder.
- **Dropbox** uses app-folder access with `files.content.read`,
  `files.content.write`, `files.metadata.read` and `account_info.read`.

The files are stored in the provider account you choose. Helix does not route
them through a Helix server.

## Google API limited use

Helix's use and transfer to any other app of information received from Google
APIs will adhere to the
[Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy),
including the Limited Use requirements.

In particular, Helix does not:

- sell Google user data;
- use Google user data for advertising;
- use Google user data to train generalized AI or machine-learning models;
- allow humans to read Google user data, unless you ask for support, it is
  necessary for security or legal reasons, or the data is aggregated and
  anonymized.

Helix uses Google Drive data only to provide the cloud-save and profile-sync
features you enable. You can revoke access at any time from your Google Account
permissions page or by disconnecting Google Drive in Helix settings.

## Public profiles and community content

Profile visibility is opt-in. If you publish profile fields, other users can
see them. Posts, comments and votes are public to the community. Do not post
personal information you do not want to be public.

## Retention and deletion

- Disconnecting a cloud provider removes the stored refresh token from your
  device. Files already written to your cloud account remain there until you
  delete them in that provider.
- Deleting a local profile or clearing the launcher database removes local
  data from that device.
- To delete a Helix account and its community content, email
  [pns2051gaimer@gmail.com](mailto:pns2051gaimer@gmail.com) from the address
  associated with the account, or use the account deletion control if it is
  available in your build.
- Server logs and backups may retain limited records for a short period for
  security and operations before they expire.

## Security

Helix uses HTTPS for network requests, the operating system credential store
for tokens, and password hashing for accounts. No system is perfectly secure;
keep your device and provider accounts protected.

## Children

Helix is not directed at children under 13. Do not create an account or connect
cloud storage if you are under the age required by your local law.

## Changes

We may update this policy when the product changes. The effective date at the
top of this page shows the latest revision. Material changes will be announced
on the website or in the launcher.

## Contact

Email [pns2051gaimer@gmail.com](mailto:pns2051gaimer@gmail.com) for privacy
questions, data access, correction or deletion requests.
