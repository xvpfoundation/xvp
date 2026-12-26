import assert from 'node:assert/strict'

// Both simulators can be booted on a single host. Keep the requested device
// explicit and retain its original id= selector in playback reports.
export function appleSimulator(platform, env = process.env) {
  assert.ok(platform === 'iOS' || platform === 'tvOS', 'Expected iOS or tvOS')
  const key = platform === 'tvOS' ? 'XVP_TV_SIMULATOR' : 'XVP_SIMULATOR'
  const selector = env[key]
  assert.match(
    selector ?? '',
    /^id=[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i,
    `Set ${key}=id=<UUID>`,
  )
  return { selector, destination: `platform=${platform} Simulator,${selector}` }
}
