import { FuseV1Options, FuseVersion } from '@electron/fuses';
import { MakerDeb } from '@electron-forge/maker-deb';
import { MakerDMG } from '@electron-forge/maker-dmg';
import { MakerSquirrel } from '@electron-forge/maker-squirrel';
import { MakerZIP } from '@electron-forge/maker-zip';
import { FusesPlugin } from '@electron-forge/plugin-fuses';
import { VitePlugin } from '@electron-forge/plugin-vite';
import path from 'node:path';
import type { ForgeConfig } from '@electron-forge/shared-types';
import {
  agentIdentifier,
  agentRequirement,
  appBundleName,
  appDisplayName,
  appExecutableName,
  appIdentifier,
  appRequirement,
  entitlementsFile,
  macInfoPlist,
} from './mac-bundle.mjs';
import {
  isMainExecutable,
  mainEntitlementsFile,
  passkeySigningFromEnv,
  PROFILE_VARIABLE,
} from './mac-passkeys.mjs';
import { withPasskeysModule } from './native/build-passkeys.mjs';
import { agentName } from './src/agent-service';

type OsxSignOptions = Exclude<
  NonNullable<NonNullable<ForgeConfig['packagerConfig']>['osxSign']>,
  boolean
>;

// The signed release job (.github/workflows/release.yml) imports the Developer ID certificate into a keychain
// of its own with scripts/macos-import-certificate.sh and sets these. Without them (a pull request, a
// developer's Mac) the app gets an ad hoc signature.
const identity = process.env.MAC_SIGN_IDENTITY;
const keychain = process.env.MAC_SIGN_KEYCHAIN;

// Native passkeys (docs/passkeys-on-macos.md): with a provisioning profile in the environment, the main program of a
// Developer ID build is signed with the entitlements of the team, and the profile goes into the app. Without
// one, the signature is what it always was. A profile cannot go into an ad hoc build, so it needs the identity.
const passkeys = (() => {
  if (process.platform !== 'darwin') return undefined;
  const signing = passkeySigningFromEnv(process.env);
  if (signing !== undefined && !identity) {
    throw new Error(
      `${PROFILE_VARIABLE} is set, and a profile can be embedded only in an app signed with MAC_SIGN_IDENTITY.`,
    );
  }
  return signing;
})();

// Signed with the hardened runtime and a secure timestamp (the packager's defaults), as the notarization
// requires. Electron and its helpers get the packager's default entitlements; the agent, which is a program of
// its own inside the app, gets only the one that lets it send Apple Events. The main program gets the
// entitlements of the team as well, for passkeys, and only when the environment asks for them.
const developerIdSign: OsxSignOptions = {
  identity,
  keychain,
  // The packager's default is to go on after a failed signature with a warning that Forge does not show, which
  // hides the cause. Fail at the signature instead.
  continueOnError: false,
  ...(passkeys ? { provisioningProfile: passkeys.profile } : {}),
  optionsForFile: (file) => ({
    hardenedRuntime: true,
    ...(path.basename(file) === agentName ? { entitlements: path.resolve(entitlementsFile) } : {}),
    ...(passkeys && isMainExecutable(file) ? { entitlements: mainEntitlementsFile(passkeys) } : {}),
  }),
};

// Ad hoc signature of the whole bundle, made after the fuses are flipped: an unsigned arm64 app does not start,
// and the packager's own signature does not survive the fuses. It has no hardened runtime: the library
// validation of that needs a Team ID, which an ad hoc signature lacks, so dyld would refuse Electron Framework.
// A Developer ID has a Team ID, so the signed build has the hardened runtime.
// The agent and the app get a requirement each, naming their identifier: without it a grant holds for one build
// only (Accessibility and Automation for the agent, the keychain entry "Construct Browser Safe Storage" for the
// app). A Developer ID signature needs none, as its requirement names the team.
const fixedRequirement = (file: string) => {
  // The memory helper has the same bundle name as the app, so it is told apart by its place in the app.
  if (file.endsWith(path.join('Contents', 'Resources', 'Construct.app'))) {
    return {
      requirements: '=designated => identifier "cf.construct.memory"',
      additionalArguments: ['--identifier', 'cf.construct.memory'],
    };
  }
  switch (path.basename(file)) {
    case agentName:
      return {
        requirements: `=${agentRequirement}`,
        additionalArguments: ['--identifier', agentIdentifier],
      };
    case appBundleName:
      return {
        requirements: `=${appRequirement}`,
        additionalArguments: ['--identifier', appIdentifier],
      };
    default:
      return {};
  }
};

const adHocSign: OsxSignOptions = {
  identity: '-',
  identityValidation: false,
  optionsForFile: (file) => ({ hardenedRuntime: false, ...fixedRequirement(file) }),
};

// Notarization (and stapling of the ticket to the app) only for a signed build, with the login of the release
// environment, read by name.
const appleId = process.env.APPLE_ID;
const appleIdPassword = process.env.APPLE_APP_SPECIFIC_PASSWORD;
const teamId = process.env.APPLE_TEAM_ID;
const osxNotarize =
  identity && appleId && appleIdPassword && teamId
    ? { appleId, appleIdPassword, teamId }
    : undefined;

// The Mac update: a ZIP of the app, and, with `CONSTRUCT_UPDATE_URL`, the RELEASES.json that names it as
// the current release. Both are published under `<CONSTRUCT_UPDATE_URL>/darwin/<arch>/`, where the app looks.
const updateBase = process.env.CONSTRUCT_UPDATE_URL?.trim().replace(/\/+$/, '') ?? '';

const config: ForgeConfig = {
  packagerConfig: {
    asar: true,
    appBundleId: appIdentifier,
    // The packager adds the extension the system wants: .icns on macOS, .ico on Windows.
    icon: 'assets/icon',
    ...(process.platform === 'darwin'
      ? { osxSign: identity ? developerIdSign : adHocSign, osxNotarize }
      : {}),
    // The name the person sees. `productName` in package.json stays "Construct Browser": Electron keeps the app's
    // data folder and its keychain entry "Construct Browser Safe Storage" under it, so renaming it would lose both.
    name: appDisplayName,
    // The name of the program in the package: /usr/bin/construct-browser, not the product name with a space.
    executableName: appExecutableName,
    // Only macOS reads these keys; the other systems ignore them.
    extendInfo: macInfoPlist,
    // The agent is its own program: it goes next to the app, outside the asar archive,
    // and the app finds it in `process.resourcesPath`.
    extraResource: [
      `../target/release/${agentName}`,
      ...(process.platform === 'darwin' ? ['../target/release/Construct.app'] : []),
    ],
  },
  rebuildConfig: {},
  hooks: {
    // The native module of the system's passkeys (native/passkeys/passkeys.mm) is built on a Mac, with the compiler
    // of Xcode, and goes into the app next to the agent, outside the archive: the app loads it from
    // `process.resourcesPath` once its signature has Apple's browser entitlement. A build that is to carry
    // the entitlement fails without it; any other Mac without a compiler packages the app without the module.
    generateAssets: (forgeConfig, platform) => {
      if (forgeConfig.packagerConfig === undefined) return Promise.resolve();
      forgeConfig.packagerConfig.extraResource = withPasskeysModule(
        forgeConfig.packagerConfig.extraResource,
        {
          platform,
          required: passkeys?.browserEntitlement === true,
        },
      );
      return Promise.resolve();
    },
  },
  makers: [
    new MakerSquirrel({
      authors: 'Constructor Fabric Foundation',
      setupExe: 'construct-browser-x64-Setup.exe',
      setupIcon: 'assets/icon.ico',
    }),
    new MakerDMG({ icon: 'assets/icon.icns' }),
    new MakerZIP(
      (arch) =>
        updateBase === '' ? {} : { macUpdateManifestBaseUrl: `${updateBase}/darwin/${arch}` },
      ['darwin'],
    ),
    new MakerDeb({
      options: {
        name: 'construct-browser',
        bin: 'construct-browser',
        productName: appDisplayName,
        genericName: appDisplayName,
        icon: 'assets/icon.png',
      },
    }),
  ],
  plugins: [
    new VitePlugin({
      build: [
        {
          entry: 'src/main.ts',
          config: 'vite.main.config.mts',
          target: 'main',
        },
        {
          entry: 'src/preload.ts',
          config: 'vite.preload.config.mts',
          target: 'preload',
        },
      ],
      renderer: [
        {
          name: 'main_window',
          config: 'vite.renderer.config.mts',
        },
      ],
    }),
    // Fuses are used to enable/disable various Electron functionality
    // at package time, before code signing the application
    new FusesPlugin({
      version: FuseVersion.V1,
      [FuseV1Options.RunAsNode]: false,
      [FuseV1Options.EnableCookieEncryption]: true,
      [FuseV1Options.EnableNodeOptionsEnvironmentVariable]: false,
      [FuseV1Options.EnableNodeCliInspectArguments]: false,
      [FuseV1Options.EnableEmbeddedAsarIntegrityValidation]: true,
      [FuseV1Options.OnlyLoadAppFromAsar]: true,
    }),
  ],
};

export default config;
