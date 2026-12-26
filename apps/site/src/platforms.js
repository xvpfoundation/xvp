// The platform pages. All of it is extra: the pages read the same without them.

// macOS: a key of the list lights up while the visitor holds it.
const keys = document.querySelector('.keys')
if (keys) {
  const names = { ' ': 'Space', ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓' }
  const caps = [...keys.querySelectorAll('[data-key]')]
  const light = (event, on) => {
    const name = names[event.key] ?? event.key.toUpperCase()
    for (const cap of caps) if (cap.dataset.key === name) cap.classList.toggle('down', on)
  }
  addEventListener('keydown', (event) => light(event, true))
  addEventListener('keyup', (event) => light(event, false))
  addEventListener('blur', () => caps.forEach((cap) => cap.classList.remove('down')))
}

// macOS: the pictures behind the other tabs load when the first one comes near.
const tour = document.querySelector('.tour')
if (tour)
  new IntersectionObserver(
    ([{ isIntersecting }], observer) => {
      if (!isIntersecting) return
      observer.disconnect()
      for (const image of tour.querySelectorAll('img')) image.loading = 'eager'
    },
    { rootMargin: '50%' },
  ).observe(tour)

// Web: run the lines that the page shows. The SDK and the film load on request.
const run = document.querySelector('#run')
if (run) {
  const stage = document.querySelector('#stage')
  const result = document.querySelector('#run-result')
  const address = '/sdk/index.js'
  let player
  const label = () => (run.textContent = player.state === 'playing' ? 'Pause' : 'Play')

  async function start() {
    run.disabled = true
    result.textContent = 'Loading the SDK…'
    try {
      const { createPlayer } = await import(address)
      const made = await createPlayer(stage)
      result.textContent = 'Opening the video…'
      const from = performance.now()
      await made.open('/night-signal.mp4')
      const took = Math.round(performance.now() - from)
      player = made
      stage.classList.add('on')
      result.textContent = `First picture after ${took} ms, over your connection.`
      player.on('statechange', label)
      player.play()
      label()
    } catch (error) {
      console.error('XVP Web SDK:', error)
      stage.replaceChildren()
      result.textContent = 'This browser could not run it. Try a current version.'
    }
    run.disabled = false
  }
  run.addEventListener('click', () => {
    if (!player) start()
    else if (player.state === 'playing') player.pause()
    else player.play()
  })
  for (const intent of ['pointerenter', 'focus'])
    run.addEventListener(
      intent,
      () => import(address).then((sdk) => sdk.preload()).catch(() => {}),
      {
        once: true,
      },
    )
  run.hidden = false
}
