import { defineConfig } from '@playwright/test'

import { prepareFirefoxRunner } from './lab/web/browsers.mjs'

const browser = process.env.XVP_BROWSER ?? 'chrome'
if (!['chrome', 'firefox', 'webkit'].includes(browser))
  throw new Error('Set XVP_BROWSER to chrome, firefox or webkit.')

if (browser === 'firefox') prepareFirefoxRunner()

// The installed Chrome quits after half a minute while an update waits for it.
const { XVP_CHROME: executablePath } = process.env
const chrome = executablePath ? { launchOptions: { executablePath } } : { channel: 'chrome' }

export default defineConfig({
  fullyParallel: true,
  workers: process.env.XVP_TEST_SERIAL === '1' ? 1 : 3,
  testDir: './packages/xvp-web/tests',
  testMatch: '**/*.spec.mjs',
  globalSetup: './packages/xvp-web/tests/prepare.mjs',
  use: {
    ...(browser === 'chrome' ? chrome : { browserName: browser }),
    baseURL: 'http://127.0.0.1:5183',
  },
  webServer: {
    command: 'npm run preview -- --host 127.0.0.1 --port 5183 --strictPort',
    url: 'http://127.0.0.1:5183',
  },
})
