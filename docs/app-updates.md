# App updates

The desktop app updates itself on macOS. It looks for a new version at start, every 4 hours, from
**Check for Updates…** in the app menu, and from the update item at the bottom of the sidebar. A new
version downloads at once, and the item then says **Restart to update**.

A build updates only when it is made with an update address:

```sh
cd app
pnpm version --no-git-checks --no-git-tag-version --allow-same-version "1.0.$BUILD_NUMBER"
CONSTRUCT_UPDATE_URL=https://updates.example/construct pnpm run make
```

Without `CONSTRUCT_UPDATE_URL` the app does not look for updates, and shows no update item.

## What the build writes

The ZIP maker puts two files in `app/out/make/zip/darwin/<arch>/`:

- `Construct-darwin-<arch>-<version>.zip`, the app.
- `RELEASES.json`, the manifest. The maker reads the published manifest at
  `<CONSTRUCT_UPDATE_URL>/darwin/<arch>/RELEASES.json`, adds this version and makes it the current
  release. A missing manifest (404) starts a new one. A server that does not answer fails the build.

Publish both files to `<CONSTRUCT_UPDATE_URL>/darwin/<arch>/`, the ZIP first. The app reads the
manifest from there over plain HTTP(S), with no sign-in, so the address must be public.

## Versions

Squirrel.Mac installs the current release when its version differs from the running app's. Each
build needs a version of its own: set it with `pnpm version` before `pnpm run make`, as above. Builds
with the same version never update each other.

## Signing

Squirrel.Mac needs a signed app, and checks that the update meets the signature requirement of the
running app. Updates are meant for builds signed with the Developer ID; an ad hoc build may find a
new version and then fail to install it, and the item says the check failed.

## Windows

Not done. Squirrel.Windows needs `RELEASES` and the `.nupkg` files that the Squirrel maker writes,
published over HTTPS, and the installed app has to read them. Only the installer is published now.
