import { defineConfig } from 'vite';

// https://vitejs.dev/config
export default defineConfig({
  define: {
    // The address the Glasshouse page opens first can be given when the app is packaged, for an
    // environment of one's own: `CONSTRUCT_GLASSHOUSE_URL=https://… pnpm run make`. Without it the
    // public address of `src/glasshouse.ts` opens. The address is in the package, so it is not a place for a secret.
    __GLASSHOUSE_PACKAGED_START_ADDRESS__: JSON.stringify(
      process.env['CONSTRUCT_GLASSHOUSE_URL'] ?? '',
    ),
    // The address of the feedback service the app posts to can be given when the app is packaged:
    // `CONSTRUCT_FEEDBACK_URL=https://… pnpm run make`. Without it, `http://localhost:8080`.
    __FEEDBACK_PACKAGED_ADDRESS__: JSON.stringify(process.env['CONSTRUCT_FEEDBACK_URL'] ?? ''),
    // The address the updates are published under, laid out by system and architecture as the ZIP
    // maker writes them: `CONSTRUCT_UPDATE_URL=https://… pnpm run make`. Without it the app does not update.
    __UPDATE_PACKAGED_ADDRESS__: JSON.stringify(process.env['CONSTRUCT_UPDATE_URL'] ?? ''),
    // A demo build, made with `CONSTRUCT_DEMO_BUILD=1 pnpm run make`, reads the macOS setting
    // `GlasshouseAllowsCapture` that lets a screen share show the Glasshouse page. A build without it
    // never reads the setting, so protection is always on. The flag is fixed in the package.
    __GLASSHOUSE_DEMO_BUILD__: JSON.stringify(process.env['CONSTRUCT_DEMO_BUILD'] === '1'),
  },
});
