# Passkeys on macOS

This page says how the pages of the Construct Browser app (the tabs of the Browser page and the link panel) use
passkeys on macOS, what has been tried and what has not, what the signed build needs from the Apple developer team,
and what the Account Holder of that team does to give it. Developers read the first sections; the Account Holder
reads the rest.

## What works in which build

| Build                                                                                        | Touch ID passkeys | Passkeys of the system (iCloud Keychain, passkey apps, a phone, a security key) | What a page sees                                                                             |
| -------------------------------------------------------------------------------------------- | ----------------- | ------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| Ad hoc: a local build, a pull request, a snapshot, `npm start`                               | No                | No                                                                              | As before: a security key on USB works, and a small notice offers the system browser.        |
| Developer ID with the provisioning profile (a release)                                       | Yes               | No                                                                              | Touch ID works. The notice stays: a request that Touch ID has no passkey for still waits.    |
| The same, with Apple's browser entitlement granted, switched on, and the native module built | Yes               | Yes, for any site, with the page's real origin (see what is proven below)       | The sheet of macOS takes a plain request for a public key. What it hands back goes as above. |

Electron's call that turns Touch ID on covers the whole app, not only the link panel. The other web views, such as the
Glasshouse page, get Touch ID as well; only the link panel lets the person choose the account of a passkey that the
site finds on its own, so there a sign-in that needs that choice is cancelled, as it was before.

A Touch ID passkey stays on this Mac, in this app. It is not the passkey that Safari or iCloud Keychain holds, and a
site that has only the latter needs the system's passkeys (third row) or the system browser, which the notice offers.

The app reads its own signature when it starts. Where the signature has no keychain group of a team (an ad hoc
build, a development run, an app signed without the profile), or macOS refuses the call, it does nothing and the
pages behave as before; the reason goes to the log as `Passkeys of macOS are off (...)`. Where the signature has the
browser entitlement but the native module cannot be loaded, the log says `Passkeys of the system are not served by the app: ...` and Electron's own call serves them, as it did before the module existed. The code is in
`app/src/native-passkeys.ts`.

## Who answers which request

With the browser entitlement and the native module, a page's `navigator.credentials.create` and `get` go like this:

| Request                                                                                                                                                                                               | Answered by                                                                                                                                                                                                 |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A plain request for a public key, from the page that the view shows, over HTTPS or on `localhost`, with the page in front and no other kind of credential in the call                                 | Apple's browser API, through the native module, with the real origin and the relying party id of the page. The system's sheet shows iCloud Keychain, other providers, a phone by QR code and security keys. |
| `isUserVerifyingPlatformAuthenticatorAvailable()` and `getClientCapabilities()`                                                                                                                       | The module's status: true when the system's sheet takes requests, otherwise what Chromium says.                                                                                                             |
| A conditional (autofill) request, one with an extension that the sheet does not serve (PRF, large blob, ...), a relying party id that the origin may not claim, an empty user name, an invalid option | Chromium's own WebAuthn, unchanged, which gives the exact error or serves it with Touch ID and USB keys.                                                                                                    |
| A frame of another origin, a document with an opaque origin, a page that is not in front, a window that is not visible                                                                                | Chromium's own WebAuthn, unchanged.                                                                                                                                                                         |
| The person says no to the system's question whether the app may use passkeys, or the sheet reports that it cannot serve the request                                                                   | Chromium's own WebAuthn, unchanged.                                                                                                                                                                         |
| A build without the entitlement, or without the module                                                                                                                                                | As in the first two rows of the table above.                                                                                                                                                                |

Why Apple's browser API, and not Electron's `platformPasskeys`. Electron 45's `app.configureWebAuthn({ platformPasskeys })`
is the mode for an app's own associated domains: its request takes a challenge and no origin (the typings, and
the strings of the framework binary), so macOS puts `https://<relying party id>` into the client data that the
site's server verifies, instead of the origin of the page, and it refuses a request from a frame. Apple's browser
API (`ASAuthorizationWebBrowserPublicKeyCredentialManager`, and the client-data requests of
`ASAuthorizationPlatformPublicKeyCredentialProvider` since macOS 13.5, and of the security-key provider since 14.4)
takes the origin from the caller, which is what a browser has to give. So with the module Electron's
`platformPasskeys` is left off, and Touch ID stays configured through Electron for what the module hands back.
The browser APIs of macOS have no conditional (autofill) mode, so those requests are not served by the sheet.

## What is proven, and what is not

Proven, by tests that run without the grant:

- The native module compiles for both architectures with the installed Xcode, with every warning an error; it loads
  in Electron 45, answers `status`, refuses a request without the entitlement, and delivers its answer from the
  main queue so that the page's promises continue at once (a windowless Electron main process; also CI on macOS).
- The package of the app takes the module in (`Contents/Resources/passkeys.node`, universal, signed with the rest;
  checked on an ad hoc package), and the release check of the signed build fails without it.
- The page script, the bridge, the service and the planning of requests, with a fake module (`app/unit`), and in a
  real Electron with a hidden window (`app/tests/native-passkeys.spec.ts`): a stand-in site asks for a passkey, a
  software authenticator in the place of the module answers, and the site verifies what comes back the way a
  relying party does (challenge, origin, hash of the relying party id, flags, a signature over the authenticator
  data and the hash of the client data, a counter that grows). That shows the path from the page to the module
  and back, the real origin in the request, the conversion of the attestation to a public key, abort signals,
  a page that goes away, a second request while one waits, a frame of another origin, what is handed back to
  Chromium, and the unsigned case.

Not proven, because it needs the signed build and Apple's grant:

- Apple's sheet itself: a real ceremony, iCloud Keychain, a passkey app of another provider, a phone by QR code, a
  security key through the sheet, and the question whether the app may use passkeys.
- That the client data of Apple's `ASPublicKeyCredentialClientData` results verify at real relying parties.
- That `passkeys.node`, signed with the Developer ID of the team, loads under the hardened runtime inside the
  signed app, and that macOS starts the app with the provisioning profile that carries the browser entitlement.

The first thing to do with a signed build that has the grant is to try one sign-in with a passkey from iCloud
Keychain, one registration, a phone by QR code and a USB key, on a real site and on `https://webauthn.io`.

## How it is built

| File                              | What it is                                                                                                                                                                                                          |
| --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `app/native/passkeys/passkeys.mm` | The Node-API module in Objective-C++: create, get, cancel, status. It takes JSON, gives JSON with the code and domain of Apple's errors. It refuses before touching the API when the process lacks the entitlement. |
| `app/native/build-passkeys.mts`   | Builds it with `xcrun clang++`, universal. `npm run build:passkeys` builds it by hand.                                                                                                                              |
| `app/src/passkey-request.ts`      | Plans a request (origin, relying party id against the public suffix list, timeouts), and turns an answer into what WebAuthn gives a page.                                                                           |
| `app/src/browser-passkeys.ts`     | The service in the main process: one sheet at a time, timeouts, cancel, loading of the module.                                                                                                                      |
| `app/src/passkey-bridge.ts`       | The page script and its main-process side, installed over the page's DevTools session beside the notice (`app/src/passkey.ts`).                                                                                     |
| `app/src/native-passkeys.ts`      | Reads the signature, configures Touch ID, and starts the service when the entitlement and the module are there.                                                                                                     |

The page has no preload and no Node. It reports a request to the main process through a DevTools binding, and the
origin of the request is the one that the browser holds for the document, which must be the origin of the page that
the view shows: a page that names another origin, or sits in a frame of another one, is not served. The script takes
the reporting function off the page; a page that still reached it (a frame it makes itself, say) would get nothing
beyond what `navigator.credentials` gives it, because the main process checks every field again. The page cannot
reach the native module.

`npm run build:passkeys` needs Xcode or its command line tools. The package builds the module itself on a Mac
(`generateAssets` in `app/forge.config.mts`); a Mac without a compiler packages the app without it and says so, and
a build that carries the browser entitlement fails instead.

The structure follows ideas of two MIT-licensed projects, `0-AI-UG/cate` (its native passkeys addon and the page
bridge of its browser) and `iamEvanYT/electron-webauthn` (an addon over the same Apple APIs for Electron): JSON in
and out, one controller for platform and security-key requests, and the browser authorization asked first. No code
of theirs is in this repository; the module was written from Apple's headers.

## How the build is signed for it

Touch ID passkeys need a keychain group in the signature of the app, and macOS honours that only for an app that
carries a provisioning profile of its team. So a build with `MAC_PROVISIONING_PROFILE` set signs the main program
of the app, and only it, with these entitlements, and embeds the profile as `Contents/embedded.provisionprofile`.
The helpers, the frameworks and the agent are signed as before.

| Entitlement                                             | Value                                                                  |
| ------------------------------------------------------- | ---------------------------------------------------------------------- |
| `com.apple.application-identifier`                      | `<team>.cf.construct.browser`                                          |
| `com.apple.developer.team-identifier`                   | `<team>`                                                               |
| `keychain-access-groups`                                | `<team>.cf.construct.browser.webauthn`, or `MAC_KEYCHAIN_ACCESS_GROUP` |
| `com.apple.developer.web-browser.public-key-credential` | Only when `MAC_BROWSER_PASSKEY_ENTITLEMENT` is `1`                     |

The main program keeps the entitlements that Electron's packager gives it (the JIT among them), so the hardened
runtime is as before. The code is `app/mac-passkeys.mts` and `app/forge.config.mts`.

| Variable                          | Meaning                                                                                            |
| --------------------------------- | -------------------------------------------------------------------------------------------------- |
| `MAC_SIGN_IDENTITY`               | The Developer ID Application identity. A profile needs it; the release job sets it.                |
| `MAC_PROVISIONING_PROFILE`        | Path of the Developer ID `.provisionprofile` file. Without it, nothing above applies.              |
| `APPLE_TEAM_ID`                   | The ten-character team identifier, which the notarization reads as well. Required with a profile.  |
| `MAC_KEYCHAIN_ACCESS_GROUP`       | Optional: a keychain group of your own. It has to start with `<team>.`                             |
| `MAC_BROWSER_PASSKEY_ENTITLEMENT` | Optional: `1` adds Apple's browser entitlement. Off by default. It needs a profile that allows it. |

A build with a variable that does not fit (a profile that is not a file, no team, the browser switch with no
profile) fails when Forge loads its configuration, instead of making an app that quietly lacks passkeys.

The native module of the system's passkeys goes into the app as `Contents/Resources/passkeys.node`, next to the
agent, and is signed by the Developer ID like the other programs: the hardened runtime loads only a library that the
same team signed. It carries no entitlements of its own.

To build on your own Mac with your own certificate and profile:

```bash
export MAC_SIGN_IDENTITY="Developer ID Application: Your Team (ABCDE12345)"
export MAC_PROVISIONING_PROFILE=$HOME/construct-browser.provisionprofile
export APPLE_TEAM_ID=ABCDE12345
(cd app && npm run package)
scripts/macos-check-passkey-signing.sh "app/out/Construct Browser-darwin-arm64/Construct Browser.app"
```

The release workflow does the same in the signed job, from the `release` environment, and fails the job when
`scripts/macos-check-passkey-signing.sh` finds that the profile is missing, expired, for another team or App ID, or
lacks the keychain group, or is not a Developer ID profile, or does not list the certificate that signed the app
(a renewed certificate needs a new profile), or that the signature lacks an entitlement above, or that another
program of the app carries them. With the browser entitlement on, it also fails when the app has no
`passkeys.node`, or it is not built for both architectures, or another team signed it.
`scripts/test-macos-check-passkey-signing.sh` tries that check on small apps signed ad hoc, so it needs no
certificate.

## What the Account Holder does

Everything below happens in the Apple Developer account of the team that owns the app, at
[developer.apple.com/account](https://developer.apple.com/account), under Certificates, Identifiers & Profiles.
Apple changes the names of its pages now and then; the steps keep their order.

### 1. Create the Developer ID Application certificate

1. In Keychain Access, choose Certificate Assistant, then Request a Certificate from a Certificate Authority, enter
   an e-mail address and a name, choose Saved to disk, and save the request (`.certSigningRequest`).
1. In Certificates, add one of the type **Developer ID Application**, upload the request and download the
   certificate (`.cer`).
1. Open the `.cer` file so that Keychain Access adds it next to its private key. In the login keychain, select the
   certificate with its key, choose Export, and save a `.p12` file with a password you will keep.

Keep the `.p12` file and its password where only the people who release the app can read them.

### 2. Register the App ID

In Identifiers, add an **App ID** of the type App, with an **explicit** Bundle ID of exactly
`cf.construct.browser`. Touch ID passkeys need no capability on it: a profile made in the portal allows the
keychain groups that start with the team identifier, and the release check confirms it.

### 3. Make the provisioning profile

In Profiles, add one under Distribution of the type **Developer ID** (the one for macOS), choose the App ID
`cf.construct.browser` and the Developer ID Application certificate of step 1, name it, and download the
`.provisionprofile` file. It has an expiry date, and the release stops with an expired profile: make a new one before
that date and set it as in step 5.

### 4. Collect what the notarization needs

- The **Team ID** (Membership details).
- The **Apple ID** that notarizes, and an **app-specific password** for it, made at
  [account.apple.com](https://account.apple.com) under Sign-In and Security.

### 5. Hand it over

The person who administers the repository puts these into the `release` environment of its GitHub Actions with
`scripts/setup-release-environment.sh`, which also checks the files (the certificate is a Developer ID Application
certificate; the profile belongs to the team and allows a keychain group). `DRY_RUN=1` shows what it would set.

```bash
MAC_CERTIFICATE_PATH=construct.p12 MAC_CERTIFICATE_PASSWORD=... \
APPLE_ID=... APPLE_APP_SPECIFIC_PASSWORD=... APPLE_TEAM_ID=ABCDE12345 \
MAC_PROVISIONING_PROFILE_PATH=construct-browser.provisionprofile \
  scripts/setup-release-environment.sh
```

The next release run with the secrets set signs and notarizes the disk image, embeds the profile and checks it. A run
with only some of them set fails, and says which.

### 6. Later: request Apple's browser entitlement

Touch ID passkeys cover only the passkeys made in this app. The passkeys that the person already has in iCloud
Keychain or a passkey app, and a phone or a security key, are served to a web browser through the entitlement
`com.apple.developer.web-browser.public-key-credential`. Without it macOS serves such a passkey only to an app that
the site itself names, which no site does for this one. Apple says the entitlement lets an app make passkey
requests for any relying party, and grants it to a team on request, to apps that are web browsers. Its page lists
the criteria: among them, the app declares the HTTP and HTTPS schemes in its `Info.plist`, offers a field for a URL,
search or bookmarks when it starts, and opens a URL it is given by showing that page. Construct Browser declares
`http` and `https` (`app/mac-bundle.mts`) and has an address field and bookmarks in its Browser page; whether Apple
counts it as a web browser is for the Account Holder to judge against the page, and Apple's answer may be no.
Nothing in this repository depends on the answer: the build and the app work with the switch off.

1. The Account Holder opens the page of the entitlement in Apple's documentation
   ([com.apple.developer.web-browser.public-key-credential](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.web-browser.public-key-credential)),
   follows its link to the request form for macOS, and submits the request for the App ID `cf.construct.browser`.
   Read what the form asks first, and send the request when the app meets it. Apple decides; keep the support case
   that it opens.
1. When Apple has granted it, the App ID shows the capability (Web Browser Public Key Credential). Enable it there.
1. **Make the provisioning profile again** (step 3). A profile made before does not carry the entitlement, and macOS
   refuses to start an app that signs with an entitlement its profile lacks.
1. Run `scripts/setup-release-environment.sh` again as in step 5, with the new profile as
   `MAC_PROVISIONING_PROFILE_PATH` and `MAC_BROWSER_PASSKEY_ENTITLEMENT=1` added: the script takes all of its inputs
   each time. It refuses a profile without the entitlement, and sets the variable of the same name in the `release`
   environment.

The next release signs the main program with the entitlement, builds the native module into the app, and the check
fails the job if the profile, the signature or the module lacks what it needs. The app finds the entitlement in its
own signature, loads the module and serves the system's passkeys itself, with nothing changed in the code. That the
system's sheet then works has not been tried, because the entitlement has not been granted to anyone who built this
app (see what is proven above). To turn the switch off again, run the script with
`MAC_BROWSER_PASSKEY_ENTITLEMENT=0`, which removes the variable.

## When a build does not start or has no Touch ID

- The app is killed when it starts, and the system log (Console, search `amfid` or `taskgated`) names a restricted
  entitlement: the profile inside the app does not allow what the signature claims. Compare
  `codesign -d --entitlements - --xml "Construct Browser.app"` with
  `security cms -D -i "Construct Browser.app/Contents/embedded.provisionprofile"`, and run
  `scripts/macos-check-passkey-signing.sh`.
- The app starts but Touch ID is not offered: look for `Passkeys of macOS are off` in the output of
  `"Construct Browser.app/Contents/MacOS/construct-browser"` run from a terminal. Its reason says whether the
  signature lacks the keychain group (an ad hoc build, or no profile), the macOS is older than 13, or Electron
  refused the call.
- A site says no passkey was found: Touch ID passkeys exist only for sites where one was made in this app. Use the
  system browser for the others until the browser entitlement is in place.
- The browser entitlement is on but a page still shows the notice: look for `Passkeys of the system are not served by the app` in the same output. Its reason says whether the module is missing from the app (`Contents/Resources/passkeys.node`),
  does not load (the compiler's or the loader's own words), the process has no entitlement in its signature, or the
  macOS is older than 13.5. A conditional (autofill) request, and a request that the sheet cannot serve, show the
  notice by design (see who answers which request).
