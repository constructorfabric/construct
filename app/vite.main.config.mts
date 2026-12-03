import { defineConfig } from 'vite';

// https://vitejs.dev/config
export default defineConfig({
  define: {
    // The address the Glasshouse page opens first can be given when the app is packaged, for an
    // environment of one's own: `CONSTRUCT_GLASSHOUSE_URL=https://… npm run make`. Without it the
    // public address of `src/glasshouse.ts` opens. The address is in the package, so it is not a place for a secret.
    __GLASSHOUSE_PACKAGED_START_ADDRESS__: JSON.stringify(
      process.env['CONSTRUCT_GLASSHOUSE_URL'] ?? '',
    ),
    // The origins that may have the camera, the microphone and a share of the screen, and may be
    // opened by a deep link: `CONSTRUCT_GLASSHOUSE_TRUSTED=https://a.example,https://b.example npm run make`.
    __GLASSHOUSE_PACKAGED_TRUSTED__: JSON.stringify(
      process.env['CONSTRUCT_GLASSHOUSE_TRUSTED'] ?? '',
    ),
  },
});
