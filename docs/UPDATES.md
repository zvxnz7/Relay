# Signed desktop updates

Relay can check GitHub Releases every six hours and download a verified update
in the background. **Settings → Application updates** shows the result and
offers installation. Relay refuses to install while a desktop session, terminal
or pairing host is active. Installation restarts Relay. Automatic checks can
be turned off locally.

Development builds and unconfigured releases do not contact GitHub. On Linux,
in-app updates require the AppImage distribution. Debian packages are updated
through the system package manager. The updater does not update the separate
headless agent.

## One-time release setup

1. Choose a public GitHub repository for releases. The static release feed must
   be reachable without an account. No repository is configured by default.
2. Generate a Tauri signing key on a trusted machine with
   `npm run tauri -- signer generate -w PATH_OUTSIDE_THE_REPOSITORY`.
   Keep the private key and password secret and back them up securely. Never
   commit them. Losing the key prevents existing installations from accepting
   new updates signed with another key.
3. Set `plugins.updater.pubkey` in `src-tauri/tauri.conf.json` to the complete
   contents of the generated `.pub` file. The public key can be committed.
   Set the GitHub Actions secret
   `TAURI_SIGNING_PRIVATE_KEY` to the private key file contents and, if used,
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` to its password.
4. Ensure the project version in `package.json`, `Cargo.toml` and
   `src-tauri/tauri.conf.json` agrees. Create and push a matching version tag.
   The workflow is manually dispatched. Choose **Prepare signed desktop
   release** and enter that existing tag.
5. Review the Windows NSIS and Linux AppImage assets, signatures and
   `latest.json` in the draft. Review the media source attachments and the
   [third-party media checklist](THIRD_PARTY_MEDIA.md) before publishing.
   Publish the release when ready. The first
   installation must be performed once on each machine. Later versions can
   be downloaded and installed from Settings.

The release workflow finalizes the updater manifest after both builds finish.
It checks each signature against the uploaded signature file and writes public
GitHub release download URLs for the configured repository.

The workflow builds only when manually requested. Keep the private signing
key out of the repository.

The workflow reads the public key from `tauri.conf.json` and uses it for both
the app and the bundler. A GitHub repository variable is unnecessary.

For a locally built release, set `RELAY_UPDATE_REPOSITORY` to `owner/repo`
and `RELAY_UPDATE_PUBLIC_KEY` to the complete `.pub` file contents. Run
`node scripts/prepare-updater.mjs` before building. The script validates the
public key and writes `target/relay-updater.generated.conf.json`, which Tauri
uses to sign updater artifacts. Supply the matching private key through
`TAURI_SIGNING_PRIVATE_KEY` and the password through
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if needed. Build with
`--config target/relay-updater.generated.conf.json`. Keep the private key out
of Git and generated configuration files.

## If the workflow is missing

Confirm Actions are enabled in **Settings → Actions → General**. The workflow
file must be on the default branch. A change to
`.github/workflows/signed-release.yml` on `master` runs a registration check;
it does not build or publish a release. After it completes, refresh the Actions
page and use **Prepare signed desktop release → Run workflow** with the existing
version tag.

## Security

The application accepts update URLs only under the configured repository's
HTTPS release download path. Tauri verifies the artifact signature and its
signed version before presenting installation. A newer manifest cannot make an
older signed artifact pass the version check. Downgrades are disabled.
GitHub sees ordinary update requests and the client IP address. Users can
disable automatic checks. Keep release access and signing secrets restricted.
