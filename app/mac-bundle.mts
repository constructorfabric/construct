// What macOS needs from the packaged app before it lets the agent read the front window and the browser tabs.

/** The identity of the agent in the system's privacy lists, the same as its LaunchAgent label. */
export const agentIdentifier = 'cf.construct.agent';

/**
 * How the system's privacy lists (Accessibility, Automation) recognise the agent. The default of an ad hoc signature
 * is the hash of that one build, so each update would lose the grant; the identifier stays the same between builds.
 */
export const agentRequirement = `designated => identifier "${agentIdentifier}"`;

/** The identity of the app in the system's lists: the bundle identifier, and the owner of its keychain entry. */
export const appIdentifier = 'cf.construct.browser';

/** The name the person sees: the app's bundle and its menus. `productName` stays the old name (forge.config.mts). */
export const appDisplayName = 'Construct';

/** The name of the app's bundle, which the packager makes from `appDisplayName`. */
export const appBundleName = `${appDisplayName}.app`;

/** Whether the file is the memory helper, which has the app's bundle name and is told apart by its place in it. */
export function isMemoryHelper(file: string): boolean {
  return file.endsWith(`/Contents/Resources/${appBundleName}`);
}

/** The name of the app's main program in `Contents/MacOS`, which the packager takes from `executableName`. */
export const appExecutableName = 'construct-browser';

/**
 * How macOS recognises the app. An ad hoc signature without it holds the hash of that one build, and the keychain
 * entry "Construct Browser Safe Storage", which the app creates for its own data, then asks for the login
 * password again after every update: the entry trusts the app by this requirement.
 */
export const appRequirement = `designated => identifier "${appIdentifier}"`;

/**
 * Added to the app's Info.plist. Without the description, macOS refuses the Apple Events that read browser tabs
 * and shows no prompt. The `http` and `https` schemes make the app a web browser to the system: it is offered for
 * links, and the person may choose it as the default browser (the app never does that itself). Apple grants its
 * browser entitlement for passkeys only to an app that is a web browser.
 */
export const macInfoPlist = {
  NSAppleEventsUsageDescription:
    'Construct reads the title and the address of your browser tab to count the time you spend on each website. They stay on this computer.',
  CFBundleURLTypes: [
    {
      CFBundleURLName: 'Web address',
      CFBundleURLSchemes: ['http', 'https'],
    },
  ],
};

/**
 * The entitlements for signing under the Hardened Runtime, applied by the signing commands of the README (the build
 * itself signs nothing, so it holds no certificate): only the one that lets the agent send Apple Events. */
export const entitlementsFile = 'entitlements.plist';
