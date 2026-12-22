// Mobile ESLint config (eslint-config-expo). Run with `pnpm --filter @xshare/mobile lint`.
const { defineConfig } = require("eslint/config");
const expoConfig = require("eslint-config-expo/flat");

module.exports = defineConfig([
  expoConfig,
  {
    ignores: ["dist/*", "android/*", "ios/*", ".expo/*"],
  },
]);
