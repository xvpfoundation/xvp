// The homepage around <xvp-player>: how long the first picture takes, and videos of the visitor.
// The player and its controls come from the SDK.
const player = document.querySelector('xvp-player')
const poster = player.querySelector('picture')
const theater = document.querySelector('.theater')
const tools = theater.querySelector('.file-tools')
const back = tools.querySelector('#back-to-sample')
const original = tools.querySelector('#open-mp4')
const picker = tools.querySelector('#video-file')
const line = document.querySelector('#first-picture')
const invitation = line.textContent

/** Whether the player has a video of the visitor. */
let own = false
/** When somebody asked for a picture that is not there yet. */
let asked = 0

// Every picture comes from XVP, also where the browser could play the video by itself.
const options = { output: 'managed' }

/** Play files, or return to the sample. */
function show(files) {
  const subtitles =
    files?.filter((file) => /\.(sup|srt|vtt|ass|ssa|ttml|dfxp|sub)$/i.test(file.name)) ?? []
  const videos = files?.filter((file) => !subtitles.includes(file))
  const track = (source) => ({ source, label: source.name })
  if (videos && !videos.length) {
    if (player.state === 'idle' || player.state === 'error')
      return player.showMessage('Open the subtitles together with a video.')
    return player.addSubtitles(track(subtitles[0]))
  }
  own = Boolean(files)
  theater.classList.toggle('local', own)
  poster.hidden = own
  back.hidden = !own
  original.hidden = true
  line.textContent = invitation
  player.style.removeProperty('--ratio')
  player.labels = own ? { retry: 'Choose another video' } : {}
  if (!own) return player.load()
  player.open(
    videos.map((source) => {
      const name = source.name.replace(/\.[^.]+$/, '')
      const matches = subtitles.filter(
        (file) => videos.length === 1 || file.name.startsWith(name + '.'),
      )
      return {
        source,
        options,
        subtitles: matches.map((file, i) => ({ ...track(file), default: !i })),
      }
    }),
  )
  player.play()
}

/** The first picture of a title is on the screen from the next frame on. */
function measure() {
  const from = asked
  asked = 0
  requestAnimationFrame(() => {
    // The visitor can go on to something else in this very moment.
    if (player.state === 'idle' || player.state === 'loading') return
    const wait = Math.round(performance.now() - from).toLocaleString('en-US')
    line.innerHTML = own
      ? `Your ${player.player.playback.audioOnly ? 'song' : 'video'} was ready in <strong>${wait} ms</strong>, on this device.`
      : `On screen <strong>${wait} ms</strong> after you pressed play, on this device.`
  })
}

/** Bring the whole player into view. On a laptop its controls start below the edge. Without
 * room for all of it they count more than its upper edge, which then goes under the header. */
function present() {
  const { top, bottom } = player.getBoundingClientRect()
  const header = document.querySelector('.site-header').offsetHeight
  const by = Math.max(bottom + 16 - innerHeight, Math.min(0, top - 16 - header))
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches
  if (by) scrollBy({ top: by, behavior: still ? 'instant' : 'smooth' })
}

function follow({ detail: { state, previous } }) {
  // The page goes dark for the video. See styles/motion.css.
  theater.classList.toggle('running', !player.paused)
  if (state === 'error') original.hidden = own
  if (state === 'loading') {
    original.hidden = true
    if (previous === 'idle' || previous === 'error') {
      asked = performance.now()
      present()
    }
  } else if (state === 'idle' || state === 'error') asked = 0
  else if (previous === 'loading') {
    const { width, height } = player.player.playback
    if (own && width && height) {
      player.style.setProperty('--ratio', width / height)
      present()
    }
    if (asked) measure()
  }
}

function choose() {
  // Safari allows sound only within a press, and choosing a video takes longer than that.
  if (player.state === 'idle') {
    player.open([])
    player.play()
  }
  picker.click()
}
picker.oncancel = () => {
  if (player.state !== 'idle') return
  player.pause()
  player.load()
}
picker.onchange = () => {
  const files = [...picker.files]
  // The same file again is a change, too.
  picker.value = ''
  if (files.length) show(files)
}

const inside = (event) => theater.querySelector('#player').contains(event.target)
/** A drop beside the player would make the browser leave the page. */
function drag(event) {
  if (!event.dataTransfer?.types.includes('Files')) return
  event.preventDefault()
  event.dataTransfer.dropEffect = inside(event) ? 'copy' : 'none'
  theater.classList.toggle('dragging', inside(event))
}

if (customElements.get('xvp-player')) {
  player.options = options
  player.addEventListener('statechange', follow)
  player.addEventListener('retry', (event) => {
    if (!own) return
    event.preventDefault()
    choose()
  })
  tools.querySelector('#open-video').onclick = choose
  back.onclick = () => {
    show()
    player.focus({ preventScroll: true })
  }
  addEventListener('dragenter', drag)
  addEventListener('dragover', drag)
  addEventListener('dragleave', (event) => {
    if (!event.relatedTarget) theater.classList.remove('dragging')
  })
  addEventListener('drop', (event) => {
    theater.classList.remove('dragging')
    const files = [...(event.dataTransfer?.files ?? [])]
    if (!files.length) return
    event.preventDefault()
    if (inside(event)) show(files)
  })
} else {
  line.textContent = 'The player could not start in this browser.'
  original.hidden = false
  tools.replaceChildren(original)
}
tools.inert = false
