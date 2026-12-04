# Trusted origins for the Glasshouse page

The Glasshouse page is a restricted browser: it refuses every permission and keeps itself out of
screenshots. A site that has to use the camera, the microphone or a share of the screen (an exam or
interview site, for example) can be named as **trusted**. Nothing here is specific to one site.

## What a trusted origin gets

| | Not trusted | Trusted |
| --- | --- | --- |
| Camera and microphone | refused | allowed |
| Share of the screen | refused | allowed: the first screen, no picker |
| Clipboard (read, sanitized write) | refused | allowed |
| Geolocation, notifications, devices | refused | refused |
| Window in screenshots and recordings (macOS) | hidden | visible while the page is on that origin |
| Opened by a `construct://` link | no | yes |
| Notice about screenshots on Linux | shown | not shown |

A trusted origin is an `https` origin, or `http` on `localhost` / `127.0.0.1`. An entry that is not
one is ignored. Matching is by whole origin: a sub-domain, another port or `http` instead of
`https` is another origin.

## How to name one

- At run time: `CONSTRUCT_GLASSHOUSE_TRUSTED=https://exam.example construct-browser` (comma separated).
- When packaging: `CONSTRUCT_GLASSHOUSE_TRUSTED=https://exam.example npm run make`. The list is in
  the package, so it is not a place for a secret.

Both lists are used together.

## Deep link

`construct://glasshouse?url=<address>` starts the app, or reaches the running one, and opens the
address in the Glasshouse page. The address must be on a trusted origin; any other link is ignored,
because any program or web page can start a link. The app registers the scheme when packaged
(`CFBundleURLTypes` on macOS, `x-scheme-handler/construct` in the `.deb`, at run time on Windows).

```
open "construct://glasshouse?url=https%3A%2F%2Fexam.example%2Fsession%2F42"
```

## Camera on macOS

The packaged app's `Info.plist` carries `NSCameraUsageDescription` and `NSMicrophoneUsageDescription`.
A build signed with the Hardened Runtime also needs the `com.apple.security.device.camera` and
`com.apple.security.device.audio-input` entitlements on the app and its helpers; the release job
(`forge.config.mts`) signs only the agent with entitlements, so that is still to do. An ad hoc
build (a developer's Mac, a pull request) has no Hardened Runtime and needs nothing more.
Screen sharing asks for the Screen Recording permission the first time.

## Try it

```bash
cd app
npm ci
CONSTRUCT_GLASSHOUSE_TRUSTED=http://localhost:8765 npm run package   # needs target/release/construct-agent
node demo/check.mjs        # fake camera; starts the stand-in site on :8765 and checks the rules above
node demo/stand-in-site.mjs   # the same site on its own, to try by hand
```

`demo/check.mjs` opens the app, loads the stand-in site and reports: camera and microphone granted on
the trusted origin, refused on another one; geolocation and notifications refused; a deep link to a
trusted address opens, one to another address does not. Unit tests: `unit/glasshouse-trust.test.ts`,
`unit/deep-link.test.ts`, `unit/glasshouse-view.test.ts`.

Not covered by a test: that the window is really absent from a recording (the unit test checks the
calls to `setContentProtection`), the Hardened Runtime entitlements, Windows and Linux.
