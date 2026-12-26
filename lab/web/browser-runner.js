/** Run the same in-page checks as the CLI in a disposable, same-origin frame.
 * The frame has its own decoder, DOM, audio graph and watchdog per case. */
export async function measure(item, mount, signal, software) {
  const frame = document.createElement('iframe')
  frame.title = 'Running ' + item.id
  frame.allow = 'autoplay'
  frame.tabIndex = -1
  const loaded = new Promise((resolve) => {
    frame.onload = resolve
  })
  frame.src = '/runner'
  mount.replaceChildren(frame)
  const timeout = AbortSignal.timeout(item.live ? 45000 : 32000)
  const lifetime = AbortSignal.any([signal, timeout])
  const run = async () => {
    await loaded
    lifetime.throwIfAborted()
    return frame.contentWindow.runTest(item, software)
  }
  try {
    return await Promise.race([
      run(),
      new Promise((_, reject) => {
        lifetime.addEventListener('abort', () => reject(lifetime.reason), { once: true })
      }),
    ])
  } catch {
    return {
      status: 'fail',
      reason: timeout.aborted ? 'Browser watchdog expired' : 'Test interrupted',
    }
  } finally {
    frame.remove()
  }
}
