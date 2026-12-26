import { firefox as playwrightFirefox } from 'playwright'
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
export { chromium, webkit } from 'playwright'

/** The player keeps its controls and its picture in a shadow root. Locators reach them, and code in
 * the page finds them with `part`. */
export const findParts = (page) =>
  page.addInitScript(() => {
    window.part = (selector) =>
      document.querySelector('xvp-player')?.shadowRoot.querySelector(selector) ?? null
  })

// A temporary -profile alone can still require writable Firefox app and
// cache directories. On macOS keep both inside the test's own workspace.
// Do not change browser settings, accept prompts or modify installed profiles.
function directories() {
  const root = mkdtempSync(join(tmpdir(), 'xvp-firefox-'))
  const cleanup = () => rmSync(root, { recursive: true, force: true })
  const paths = { MOZ_APP_DATA: join(root, 'app'), MOZ_LOCAL_APP_DATA: join(root, 'local') }
  try {
    for (const dir of Object.values(paths)) mkdirSync(dir)
    return { paths, cleanup }
  } catch (error) {
    cleanup()
    throw error
  }
}

// Playwright Test launches its own processes. Set only these two values
// in the runner, keeping the rest of the environment out of test reports.
export function prepareFirefoxRunner() {
  if (process.platform !== 'darwin') return
  const { paths, cleanup } = directories()
  Object.assign(process.env, paths)
  process.once('exit', cleanup)
}

export const firefox = {
  async launch(options = {}) {
    if (process.platform !== 'darwin') return playwrightFirefox.launch(options)
    const { paths, cleanup } = directories()
    try {
      const browser = await playwrightFirefox.launch({
        ...options,
        env: { ...(options.env ?? process.env), ...paths },
      })
      browser.once('disconnected', cleanup)
      return browser
    } catch (error) {
      cleanup()
      throw error
    }
  },
}
