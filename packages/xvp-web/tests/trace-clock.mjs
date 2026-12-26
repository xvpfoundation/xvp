// Install before loading the test app. Observe Web Audio resume requests
// in this page without starting an extra context or changing its policy.
// Do not collect URLs, device names, client data or any audio samples.
export async function traceClock(page) {
  await page.addInitScript(() => {
    const resume = AudioContext.prototype.resume
    const history = []
    let latest
    function record(event, ctx) {
      if (history.length === 16) history.shift()
      history.push([Math.round(performance.now()), event, ctx.state, ctx.currentTime])
    }
    const observed = new WeakSet()
    AudioContext.prototype.resume = function () {
      const result = resume.call(this)
      if (!observed.has(this)) {
        observed.add(this)
        this.addEventListener('statechange', () => record('change', this))
      }
      latest = this
      record('resume', this)
      result.then(
        () => record('running', this),
        () => record('rejected', this),
      )
      return result
    }
    window.clockTrace = () => ({
      history,
      state: latest?.state,
      time: latest?.currentTime,
      visibility: document.visibilityState,
    })
  })
}
