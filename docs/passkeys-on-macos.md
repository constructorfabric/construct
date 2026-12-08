# Passkeys on macOS

This page says what the signed Construct Browser app needs from the Apple developer team to use passkeys in its web
panel, and what the Account Holder of that team does to give it. Developers read the first two sections; the
Account Holder reads the rest.

## What works in which build

| Build                                                                 | Touch ID passkeys | Passkeys of the system (iCloud Keychain, passkey apps, a phone, a security key) | What the panel does                                                                       |
| --------------------------------------------------------------------- | ----------------- | ------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| Ad hoc: a local build, a pull request, a snapshot, `npm start`        | No                | No                                                                              | As before: a security key on USB works, and a notice offers the system browser.           |
| Developer ID with the provisioning profile (a release)                | Yes               | No                                                                              | Touch ID works. The notice stays: a request that Touch ID has no passkey for still waits. |
| The same, once Apple has granted the browser entitlement and it is on | Yes               | Yes, for any site, by Apple's description (not tried yet)                       | The sheet of macOS takes every request. A small chooser offers the two kinds.             |

Electron's call that turns this on covers the whole app, not only the link panel. The other web views, such as the
Glasshouse page, get Touch ID as well; only the link panel lets the person choose the account of a passkey that the
site finds on its own, so there a sign-in that needs that choice is cancelled, as it was before.

A Touch ID passkey stays on this Mac, in this app. It is not the passkey that Safari or iCloud Keychain holds, and a
site that has only the latter still needs the system browser (the panel offers it).

The app reads its own signature when it starts. Where the signature has no keychain group of a team (an ad hoc
build, a development run, an app signed without the profile), or macOS refuses the call, it does nothing and the
panel behaves as before; the reason goes to the log as `Passkeys of macOS are off (...)`. The code is in
`app/src/native-passkeys.ts`.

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
program of the app carries them. `scripts/test-macos-check-passkey-signing.sh` tries that check on small apps
signed ad hoc, so it needs no certificate.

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
no such schemes today, so whether Apple counts it as a web browser is for the Account Holder to judge against the
page, and Apple's answer may be no. Nothing in this repository depends on the answer: the build and the app work
with the switch off.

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

The next release signs the main program with the entitlement, and the check fails the job if the profile or the
signature lacks it. The app finds the entitlement in its own signature and then asks Electron for the passkeys of the
system as well, with nothing changed in the code. That the system's passkeys then work in Electron's web views has
not been tried, because the entitlement has not been granted to anyone who built this app. To turn the switch off
again, run the script with `MAC_BROWSER_PASSKEY_ENTITLEMENT=0`, which removes the variable.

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
