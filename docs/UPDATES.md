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
3. Set the GitHub Actions repository variable `RELAY_UPDATE_PUBLIC_KEY` to
   the complete public key printed by the CLI. Set the Actions secret
   `TAURI_SIGNING_PRIVATE_KEY` to the private key file contents and, if used,
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` to its password.
4. Ensure the project version in `package.json`, `Cargo.toml` and
   `src-tauri/tauri.conf.json` agrees. Create and push a matching version tag.
   The workflow is manually dispatched. Choose **Prepare signed desktop
   release** and enter that existing tag.
5. Review the Windows NSIS and Linux AppImage assets, signatures and
   `latest.json` in the draft. Publish the release when ready. The first
   installation must be performed once on each machine. Later versions can
   be downloaded and installed from Settings.

The workflow builds only when manually requested. This repository does not
include a production signing key, a configured remote or a published release.
No release or installer has been produced by the development workflow.

For a locally built release, set `RELAY_UPDATE_REPOSITORY` to `owner/repo`
and `RELAY_UPDATE_PUBLIC_KEY` to the public key before building. The key is
embedded in the application. The matching private key is supplied only to
the bundler through Tauri's signing environment variables. Enable signed
artifacts with `--config src-tauri/tauri.updater.conf.json` when building
an authorized release.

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
