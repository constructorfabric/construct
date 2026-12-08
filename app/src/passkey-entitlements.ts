/**
 * The entitlements of the signature that native passkeys on macOS depend on. The build puts them into
 * the signature of the app (`mac-passkeys.mts`), and the app reads them back from its own signature
 * to see what it may use (`native-passkeys.ts`), so both name them from here.
 */

/** The keychain groups the app may keep items in; Touch ID passkeys are kept in one of them. */
export const KEYCHAIN_GROUPS_ENTITLEMENT = 'keychain-access-groups';

/** The App ID of the provisioning profile, `<team>.<bundle identifier>`. */
export const APPLICATION_IDENTIFIER_ENTITLEMENT = 'com.apple.application-identifier';

/** The team that signed the app. */
export const TEAM_IDENTIFIER_ENTITLEMENT = 'com.apple.developer.team-identifier';

/**
 * Lets a web browser make passkey requests for any relying party, which is how it reaches the
 * passkeys of the system (iCloud Keychain and the apps of other providers). Apple grants it to a
 * team on request; it is switched on in the build only when the provisioning profile carries it.
 */
export const BROWSER_PASSKEY_ENTITLEMENT = 'com.apple.developer.web-browser.public-key-credential';
