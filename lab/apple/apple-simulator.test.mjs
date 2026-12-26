import assert from 'node:assert/strict'
import test from 'node:test'
import { appleSimulator } from './apple-simulator.mjs'

const phone = 'id=12345678-9abc-4def-8012-3456789abcde'
const tv = 'id=ABCDEF01-2345-4678-9ABC-DEF012345678'

test('Apple runners keep the platform and device together when both are available', () => {
  const env = { XVP_SIMULATOR: phone, XVP_TV_SIMULATOR: tv }
  for (const [platform, selector] of [
    ['iOS', phone],
    ['tvOS', tv],
  ]) {
    assert.deepEqual(appleSimulator(platform, env), {
      selector,
      destination: `platform=${platform} Simulator,${selector}`,
    })
  }
})

test('a missing or malformed simulator never silently selects another device', () => {
  assert.throws(() => appleSimulator('macOS', {}), /Expected/)
  assert.throws(() => appleSimulator('iOS', { XVP_TV_SIMULATOR: tv }), /XVP_SIMULATOR/)
  for (const selector of [
    undefined,
    'booted',
    'id=' + '-'.repeat(36),
    'id=' + 'a'.repeat(36),
    tv + ',OS=latest',
    phone + '\n',
  ]) {
    assert.throws(
      () =>
        appleSimulator('tvOS', {
          XVP_SIMULATOR: phone,
          XVP_TV_SIMULATOR: selector,
        }),
      /XVP_TV_SIMULATOR/,
    )
  }
})
