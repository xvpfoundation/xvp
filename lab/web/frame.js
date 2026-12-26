import { instrument, probe } from './probe.mjs'

// Install audio observation before the player creates its first gain node.
instrument()
// Only the output belongs in the small, read-only run preview.
const view = document.createElement('style')
view.textContent =
  'html{overflow:hidden} xvp-player::part(controls),xvp-player::part(start),xvp-player::part(retry){visibility:hidden} xvp-player::part(status){font-size:11px}'
document.head.append(view)
window.runTest = async (item, software) => {
  const state = document.querySelector('#state')
  document.querySelector('#stats').click()
  const end = performance.now() + 8000
  while (state.textContent !== 'paused') {
    if (performance.now() > end) return { status: 'fail', reason: 'Player startup timed out' }
    await new Promise((resolve) => requestAnimationFrame(resolve))
  }
  return probe({ ...item, software })
}
