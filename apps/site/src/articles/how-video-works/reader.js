// Initialize image-heavy exercises as they approach the viewport.
function whenNear(selector, setup) {
  const observer = new IntersectionObserver(
    (entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return
      observer.disconnect()
      setup()
    },
    { rootMargin: '500px' },
  )
  observer.observe(document.querySelector(selector))
}

;(() => {
  const root = document.getElementById('beam-motion-lab'),
    q = (s) => root.querySelector(s),
    sheet = q('.thumbs'),
    hero = q('.current')
  const sources = [
    'frames/motion-0.jpg',
    'frames/motion-1.jpg',
    'frames/motion-2.jpg',
    'frames/motion-3.jpg',
    'frames/motion-4.jpg',
    'frames/motion-5.jpg',
    'frames/motion-6.jpg',
    'frames/motion-7.jpg',
    'frames/motion-8.jpg',
    'frames/motion-9.jpg',
    'frames/motion-10.jpg',
    'frames/motion-11.jpg',
    'frames/motion-12.jpg',
    'frames/motion-13.jpg',
    'frames/motion-14.jpg',
    'frames/motion-15.jpg',
    'frames/motion-16.jpg',
    'frames/motion-17.jpg',
    'frames/motion-18.jpg',
    'frames/motion-19.jpg',
    'frames/motion-20.jpg',
    'frames/motion-21.jpg',
    'frames/motion-22.jpg',
    'frames/motion-23.jpg',
  ]
  const pool = sources.map((s) => {
    const el = new Image()
    el.alt = ''
    el.draggable = false
    el.loading = 'lazy'
    el.src = s
    return el
  })
  const choices = Array.from(root.querySelectorAll('button[value]')),
    run = q('#bm-run'),
    count = q('#bm-count')
  let fps = 24,
    slow = false,
    n = 0,
    playing = false,
    origin = 0,
    id = 0
  function draw() {
    hero.src = pool[(n * 24) / fps].src
    for (let i = 0; i < sheet.children.length; i++)
      sheet.children[i].classList.toggle('live', i === n)
    count.textContent = 'Frame ' + (n + 1) + ' of ' + fps
    sheet.setAttribute('aria-valuenow', String(n + 1))
    sheet.setAttribute('aria-valuetext', count.textContent)
    if (!playing && document.activeElement !== sheet)
      q('#bm-read').textContent = count.textContent + '. ' + q('#bm-detail').textContent
  }
  function arrange() {
    choices.forEach((b) =>
      b.setAttribute('aria-pressed', String(slow ? b.value === 'slow' : +b.value === fps)),
    )
    sheet.setAttribute('aria-valuemax', String(fps))
    sheet.style.setProperty('--cols', fps === 24 ? 4 : fps === 12 ? 3 : 2)
    sheet.style.setProperty('--small', fps === 24 ? 6 : fps === 12 ? 4 : 2)
    sheet.replaceChildren(...pool.filter((_, i) => i % (24 / fps) === 0))
    q('#bm-detail').textContent = slow
      ? '4 fps · 6 s loop'
      : '1 s loop · ' + Number((1000 / fps).toFixed(1)) + ' ms per frame'
    draw()
  }
  function tick(now) {
    if (!playing) return
    const k = Math.floor((Math.max(0, now - origin) * (slow ? 4 : fps)) / 1000) % fps
    if (k !== n) {
      n = k
      draw()
    }
    id = requestAnimationFrame(tick)
  }
  function pause() {
    playing = false
    cancelAnimationFrame(id)
    run.classList.remove('playing')
    run.textContent = 'Play loop'
  }
  run.onclick = () => {
    if (playing) {
      pause()
      draw()
      return
    }
    playing = true
    origin = performance.now() - (1000 * n) / (slow ? 4 : fps)
    run.classList.add('playing')
    run.textContent = 'Pause'
    id = requestAnimationFrame(tick)
  }
  function step(d) {
    pause()
    n = (n + fps + d) % fps
    draw()
  }
  function inspect(i) {
    pause()
    n = Math.max(0, Math.min(fps - 1, i))
    draw()
  }
  sheet.addEventListener('keydown', (e) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return
    const cols = getComputedStyle(sheet).gridTemplateColumns.split(' ').length
    const to = {
      ArrowLeft: n - 1,
      ArrowRight: n + 1,
      ArrowUp: n + 1,
      ArrowDown: n - 1,
      PageUp: n + cols,
      PageDown: n - cols,
      Home: 0,
      End: fps - 1,
    }
    if (Object.hasOwn(to, e.key)) {
      e.preventDefault()
      inspect(to[e.key])
    }
  })
  function point(e) {
    const target = document.elementFromPoint(e.clientX, e.clientY)
    const i = Array.prototype.indexOf.call(sheet.children, target)
    if (i >= 0 && (i !== n || playing)) inspect(i)
  }
  sheet.addEventListener('pointerdown', (e) => {
    if (!e.isPrimary || e.button !== 0) return
    sheet.setPointerCapture(e.pointerId)
    if (e.pointerType !== 'touch') point(e)
  })
  for (const name of ['pointermove', 'pointerup'])
    sheet.addEventListener(name, (e) => {
      if (e.isPrimary && sheet.hasPointerCapture(e.pointerId)) point(e)
    })
  q('#bm-back').onclick = () => step(-1)
  q('#bm-step').onclick = () => step(1)
  choices.forEach(
    (b) =>
      (b.onclick = () => {
        slow = b.value === 'slow'
        const f = slow ? 24 : +b.value
        n = Math.floor((n * f) / fps)
        fps = f
        if (playing) origin = performance.now() - (1000 * n) / (slow ? 4 : fps)
        arrange()
      }),
  )
  function restore(state) {
    const pref = state?.privateContent
    const f = [4, 12, 24].includes(pref?.fps) ? pref.fps : 24
    const k = Number.isInteger(pref?.n) && pref.n >= 0 && pref.n < f ? pref.n : 0
    if (playing && fps === f) return
    pause()
    fps = f
    n = k
    arrange()
  }
  restore()
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) pause()
  })
  new IntersectionObserver((items) => {
    if (!items[0].isIntersecting) pause()
  }).observe(root)
})()

whenNear('#beam-pixel-lab', () => {
  const root = document.getElementById('beam-pixel-lab'),
    q = (s) => root.querySelector(s)
  const img = new Image(),
    view = q('canvas'),
    ctx = view.getContext('2d', { willReadFrequently: true }),
    lens = q('.lens'),
    crop = q('.crop')
  const buttons = Array.from(root.querySelectorAll('.formats button')),
    presets = Array.from(root.querySelectorAll('[data-spot]'))
  const spots = { lamp: [0.398, 0.324], planet: [0.622, 0.403], sea: [0.762, 0.786] }
  const still = q('.still'),
    point = q('.point'),
    rgb = root.querySelectorAll('.value')
  let w = 32,
    [u, v] = spots.lamp,
    selected = 'lamp'
  for (let n = 0; n < 81; n++) lens.append(document.createElement('i'))
  function link() {
    const box = q('.scene').getBoundingClientRect(),
      a = crop.getBoundingClientRect(),
      b = lens.getBoundingClientRect()
    const d =
      'M' +
      (a.right - box.left + 3) +
      ' ' +
      (a.top - box.top) +
      ' L' +
      (b.left - box.left - 3) +
      ' ' +
      (b.top - box.top + 1) +
      ' M' +
      (a.right - box.left + 3) +
      ' ' +
      (a.bottom - box.top) +
      ' L' +
      (b.left - box.left - 3) +
      ' ' +
      (b.bottom - box.top - 1)
    root.querySelectorAll('.wire path').forEach((p) => p.setAttribute('d', d))
  }
  function paint() {
    const h = (w * 9) / 16
    for (const b of buttons) b.setAttribute('aria-pressed', String(+b.value === w))
    q('#bp-count').textContent = (w * h).toLocaleString('en-US') + ' pixels per frame'
    if (!img.naturalWidth) return
    view.width = w
    view.height = h
    ctx.imageSmoothingEnabled = true
    ctx.imageSmoothingQuality = 'high'
    ctx.drawImage(img, 0, 0, w, h)
    inspect()
  }
  const clamp = (n, max) => Math.min(max - 1, Math.max(0, Math.floor(n)))
  function inspect() {
    if (!img.naturalWidth) return
    const h = view.height,
      x = clamp(w * u, w),
      y = clamp(h * v, h)
    const left = Math.max(0, x - 4),
      top = Math.max(0, y - 4),
      cols = Math.min(w, x + 5) - left,
      rows = Math.min(h, y + 5) - top
    Object.assign(crop.style, {
      left: (100 * left) / w + '%',
      top: (100 * top) / h + '%',
      width: (100 * cols) / w + '%',
      height: (100 * rows) / h + '%',
    })
    Object.assign(point.style, {
      left: (100 * (x + 0.5)) / w + '%',
      top: (100 * (y + 0.5)) / h + '%',
      width: 100 / w + '%',
      height: 100 / h + '%',
    })
    q('.edge-note').hidden = rows === 9 && cols === 9
    const pix = ctx.getImageData(x - 4, y - 4, 9, 9).data
    const color = (i) => 'rgb(' + pix[i] + ',' + pix[i + 1] + ',' + pix[i + 2] + ')'
    Array.from(lens.children).forEach(
      (el, i) => (el.style.background = pix[4 * i + 3] ? color(4 * i) : ''),
    )
    q('.swatch').style.backgroundColor = color(160)
    rgb.forEach((value, i) => (value.textContent = pix[160 + i]))
    q('#bp-location').textContent =
      'Column ' +
      (x + 1) +
      ', row ' +
      (y + 1) +
      '. Red ' +
      pix[160] +
      ', green ' +
      pix[161] +
      ', blue ' +
      pix[162] +
      '.'
    presets.forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.spot === selected)))
    link()
  }
  function choose(name) {
    selected = name
    ;[u, v] = spots[name]
    inspect()
  }
  buttons.forEach((b) =>
    b.addEventListener('click', () => {
      w = +b.value
      paint()
    }),
  )
  presets.forEach((b) => b.addEventListener('click', () => choose(b.dataset.spot)))
  still.addEventListener('click', (e) => {
    if (!e.detail) {
      choose('lamp')
      return
    }
    const box = view.getBoundingClientRect()
    u = (e.clientX - box.left) / box.width
    v = (e.clientY - box.top) / box.height
    selected = ''
    inspect()
  })
  still.addEventListener('keydown', (e) => {
    const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowDown: [0, 1], ArrowUp: [0, -1] }[
      e.key
    ]
    if (!step || e.altKey || e.ctrlKey || e.metaKey) return
    e.preventDefault()
    const h = view.height
    u = (clamp(w * u + step[0], w) + 0.5) / w
    v = (clamp(h * v + step[1], h) + 0.5) / h
    selected = ''
    inspect()
  })
  new ResizeObserver(link).observe(q('.scene'))
  img.onload = paint
  img.src = 'frames/pixels.jpg'
  paint()
})

whenNear('#beam-diff-lab', () => {
  const root = document.getElementById('beam-diff-lab'),
    q = (s) => root.querySelector(s)
  const slider = q('input'),
    first = q('#bd-first'),
    next = q('#bd-next'),
    view = q('canvas'),
    out = view.getContext('2d')
  const frames = [
    'frames/difference-0.jpg',
    'frames/difference-1.jpg',
    'frames/difference-2.jpg',
    'frames/difference-3.jpg',
    'frames/difference-4.jpg',
    'frames/difference-5.jpg',
    'frames/difference-6.jpg',
    'frames/difference-7.jpg',
    'frames/difference-8.jpg',
    'frames/difference-9.jpg',
    'frames/difference-10.jpg',
    'frames/difference-11.jpg',
    'frames/difference-12.jpg',
  ]
  const src = frames.map((s, i) => {
    const el = new Image()
    el.onload = el.onerror = () => {
      if (i === 0 || i === slider.valueAsNumber) draw()
    }
    el.src = s
    return el
  })
  const w = view.width,
    h = view.height,
    buf = document.createElement('canvas')
  buf.width = w
  buf.height = h
  const temp = buf.getContext('2d', { willReadFrequently: true })
  const cache = []
  function pixels(i) {
    if (!cache[i]) {
      temp.drawImage(src[i], 0, 0)
      cache[i] = temp.getImageData(0, 0, w, h).data
    }
    return cache[i]
  }
  first.src = src[0].src
  function draw() {
    const n = slider.valueAsNumber,
      sec = (n / 24).toFixed(3).replace(/0$/, '')
    const gap = n + (n === 1 ? ' frame' : ' frames')
    q('#bd-reading').textContent = gap + ' · ' + sec + ' s'
    slider.setAttribute('aria-valuetext', gap + ', ' + sec + ' seconds')
    next.alt =
      'The same scene ' +
      gap +
      ' later' +
      (n >= 6 ? ', with a blue-green light above the mountains.' : '.')
    q('#bd-sec').textContent = (31.25 + n / 24).toFixed(2) + ' s'
    next.src = src[n].src
    if (!src[0].naturalWidth || !src[n].naturalWidth) {
      out.clearRect(0, 0, w, h)
      if ([src[0], src[n]].some((image) => image.complete && !image.naturalWidth))
        q('#bd-reading').textContent = 'This frame couldn’t load.'
      return
    }
    const base = pixels(0),
      later = pixels(n),
      diff = out.createImageData(w, h)
    for (let i = 0; i < base.length; i += 4) {
      const d =
        (Math.abs(base[i] - later[i]) +
          Math.abs(base[i + 1] - later[i + 1]) +
          Math.abs(base[i + 2] - later[i + 2])) /
        3
      diff.data[i + 3] = Math.max(0, d - 5) * 10
    }
    out.putImageData(diff, 0, 0)
    out.globalCompositeOperation = 'source-in'
    out.fillStyle = getComputedStyle(q('.dot')).color
    out.fillRect(0, 0, w, h)
    out.globalCompositeOperation = 'source-over'
  }
  function restore(state) {
    const v = state?.privateContent?.gap
    slider.value = Number.isInteger(v) && v >= 1 && v <= 12 ? v : 1
    draw()
  }
  slider.oninput = draw
  restore()
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', draw)
})

// A picture as the encoder sees it: 8 × 8 blocks, each a sum of 64 cosine patterns.
whenNear('#pattern-lab', () => {
  const root = document.getElementById('pattern-lab'),
    picture = root.querySelector('.pl-picture canvas'),
    spot = root.querySelector('.pl-spot'),
    detail = document.getElementById('pl-block'),
    chart = document.getElementById('pl-patterns'),
    count = document.getElementById('pl-count'),
    rounding = document.getElementById('pl-step'),
    run = document.getElementById('pl-run'),
    read = document.getElementById('pl-read'),
    presets = [...root.querySelectorAll('button[value]')],
    reduced = matchMedia('(prefers-reduced-motion: reduce)'),
    width = picture.width,
    height = picture.height,
    columns = width / 8,
    blocks = (columns * height) / 8
  // Columns and rows of blocks.
  const places = { eye: [24, 19], fur: [21, 30], sky: [8, 3] }
  let chosen = places.eye,
    parts,
    timer = 0

  // From the flat pattern to the finest, in the zigzag order in which codecs store them.
  const order = Array.from({ length: 64 }, (_, i) => [i % 8, i >> 3]).sort(
    ([a, b], [c, d]) => a + b - c - d || ((a + b) % 2 ? b - d : a - c),
  )
  const wave = (n, at) => Math.cos(((2 * at + 1) * n * Math.PI) / 16) * (n ? 0.5 : Math.SQRT1_2 / 2)
  const patterns = order.map(([u, v]) =>
    Float32Array.from({ length: 64 }, (_, i) => wave(u, i % 8) * wave(v, i >> 3)),
  )

  /** How strong each pattern is in every block, for brightness and both colors. */
  function split({ data }) {
    const planes = [0, 1, 2].map(() => new Float32Array(blocks * 64))
    const values = [0, 1, 2].map(() => new Float32Array(64))
    for (let block = 0; block < blocks; block++) {
      const left = (block % columns) * 8,
        top = Math.floor(block / columns) * 8
      for (let i = 0; i < 64; i++) {
        const p = ((top + (i >> 3)) * width + left + (i % 8)) * 4,
          y = 0.299 * data[p] + 0.587 * data[p + 1] + 0.114 * data[p + 2]
        values[0][i] = y - 128
        values[1][i] = (data[p + 2] - y) / 1.772
        values[2][i] = (data[p] - y) / 1.402
      }
      for (let k = 0; k < 64; k++)
        for (let plane = 0; plane < 3; plane++) {
          let sum = 0
          for (let i = 0; i < 64; i++) sum += values[plane][i] * patterns[k][i]
          planes[plane][block * 64 + k] = sum
        }
    }
    return planes
  }
  const step = () => Math.round(2 ** (1 + rounding.valueAsNumber / 2))
  function draw() {
    const amount = count.valueAsNumber,
      size = step(),
      view = picture.getContext('2d'),
      image = view.createImageData(width, height),
      sums = [0, 1, 2].map(() => new Float32Array(64))
    let used = 0
    for (let block = 0; block < blocks; block++) {
      for (let plane = 0; plane < 3; plane++) {
        const sum = sums[plane].fill(0)
        for (let k = 0; k < amount; k++) {
          const strength = Math.round(parts[plane][block * 64 + k] / size) * size
          if (!strength) continue
          if (!plane) used++
          for (let i = 0; i < 64; i++) sum[i] += strength * patterns[k][i]
        }
      }
      const start = Math.floor(block / columns) * 8 * width + (block % columns) * 8
      for (let i = 0; i < 64; i++) {
        const p = (start + (i >> 3) * width + (i % 8)) * 4,
          [y, blue, red] = [sums[0][i] + 128, sums[1][i], sums[2][i]]
        image.data[p] = y + 1.402 * red
        image.data[p + 1] = y - 0.344 * blue - 0.714 * red
        image.data[p + 2] = y + 1.772 * blue
        image.data[p + 3] = 255
      }
    }
    view.putImageData(image, 0, 0)
    const [column, row] = chosen
    detail.getContext('2d').drawImage(picture, column * 8, row * 8, 8, 8, 0, 0, 8, 8)
    spot.style.left = (column / columns) * 100 + '%'
    spot.style.top = ((row * 8) / height) * 100 + '%'

    // Each pattern as strong as the block has it. The others stay dark.
    const paper = chart.getContext('2d'),
      base = (row * columns + column) * 64
    let here = 0
    paper.clearRect(0, 0, chart.width, chart.height)
    for (const [k, [u, v]] of order.entries()) {
      const strength = k < amount ? Math.round(parts[0][base + k] / size) * size : 0,
        power = Math.min(1, 0.3 + Math.log2(1 + Math.abs(strength)) / 13)
      if (strength) here++
      for (let i = 0; i < 64; i++) {
        const light = strength
          ? 128 + (power * 127 * patterns[k][i]) / Math.abs(patterns[k][0])
          : 38
        paper.fillStyle = 'rgb(' + [light, light, light].map(Math.round) + ')'
        paper.fillRect(u * 36 + (i % 8) * 4, v * 36 + (i >> 3) * 4, 4, 4)
      }
    }
    for (const [slider, output, text] of [
      [count, 'pl-count-text', amount + ' of 64'],
      [rounding, 'pl-step-text', 'To the nearest ' + size],
    ]) {
      document.getElementById(output).textContent = text
      slider.setAttribute('aria-valuetext', text)
      const share = (slider.value - slider.min) / (slider.max - slider.min)
      slider.style.setProperty('--progress', share * 100 + '%')
    }
    // Say the result aloud, but not each step on the way.
    read.ariaLive = timer ? 'off' : 'polite'
    read.textContent =
      'This block uses ' +
      here +
      (here === 1 ? ' pattern' : ' patterns') +
      '. The average block uses ' +
      (used / blocks).toFixed(1).replace('.0', '') +
      '.'
  }
  function stop() {
    clearTimeout(timer)
    timer = 0
    run.textContent = 'Build picture'
    draw()
  }
  function add() {
    if (count.valueAsNumber === 64) return stop()
    count.stepUp()
    // The first patterns change the most, so they get the most time.
    timer = setTimeout(add, Math.max(50, 600 / count.valueAsNumber))
    draw()
  }
  run.onclick = () => {
    if (timer) return stop()
    if (reduced.matches) {
      count.value = 64
      return draw()
    }
    count.value = 1
    run.textContent = 'Stop'
    timer = setTimeout(add, 600)
    draw()
  }
  function look(place) {
    chosen = place
    for (const button of presets)
      button.setAttribute('aria-pressed', String(places[button.value] === place))
    draw()
  }
  for (const button of presets) button.onclick = () => parts && look(places[button.value])
  picture.onclick = (event) => {
    if (!parts) return
    const box = picture.getBoundingClientRect(),
      column = Math.floor(((event.clientX - box.left) / box.width) * columns),
      row = Math.floor((((event.clientY - box.top) / box.height) * height) / 8)
    look([Math.min(columns - 1, column), Math.min(height / 8 - 1, row)])
  }
  count.oninput = () => parts && stop()
  rounding.oninput = () => parts && draw()
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting && timer) stop()
  }).observe(root)

  const source = new Image()
  source.src = 'frames/patterns.jpg'
  source.decode().then(
    () => {
      const view = picture.getContext('2d', { willReadFrequently: true })
      view.drawImage(source, 0, 0)
      parts = split(view.getImageData(0, 0, width, height))
      run.disabled = false
      draw()
    },
    () => (read.textContent = 'The picture couldn’t load.'),
  )
})

// The motion vectors of two clips, drawn over the frame that the video shows. Each .bin is
// gzip. It starts with the number of frames, then has the type of each frame, how many
// vectors it has and how many blocks without one. Then come all vectors, one column after
// another, and the places of the blocks without one.
whenNear('#vector-lab', () => {
  const root = document.getElementById('vector-lab'),
    video = root.querySelector('video'),
    canvas = root.querySelector('canvas'),
    out = canvas.getContext('2d'),
    slider = document.getElementById('vl-frame'),
    run = document.getElementById('vl-run'),
    read = document.getElementById('vl-read'),
    choices = [...root.querySelectorAll('button[value]')]
  // What each scene shows, and the frame where it starts.
  const scenes = {
    land: ['A puffin lands beside another one, at half speed', 61],
    pull: ['The camera pulls back from a house under water, at half speed', 13],
  }
  const loaded = {}
  let scene = 'land',
    view = 'both',
    shown = scenes.land[1],
    data
  async function load(name) {
    const [response, clip] = await Promise.all(
      ['.bin', '.mp4'].map(async (end) => {
        const file = await fetch('clips/' + name + end)
        if (!file.ok) throw new Error('No clip')
        return file
      }),
    )
    const plain = response.body.pipeThrough(new DecompressionStream('gzip')),
      bytes = new Uint8Array(await new Response(plain).arrayBuffer()),
      word = (at) => bytes[at] | (bytes[at + 1] << 8),
      frames = []
    let vectors = 0,
      blocks = 0
    for (let i = 0; i < word(0); i++) {
      const at = 2 + i * 5,
        frame = { type: String.fromCharCode(bytes[at]), from: vectors, none: blocks }
      vectors += word(at + 1)
      blocks += word(at + 3)
      frames.push({ ...frame, to: vectors, end: blocks })
    }
    const start = 2 + frames.length * 5,
      column = (k) => bytes.subarray(start + k * vectors, start + (k + 1) * vectors),
      [x, y, kind, dx, dxHigh, dy, dyHigh] = [0, 1, 2, 3, 4, 5, 6].map(column)
    return {
      // Whole in memory, a clip can seek on a server without range requests too.
      clip: URL.createObjectURL(await clip.blob()),
      frames,
      x,
      y,
      kind,
      dx: (i) => (((dx[i] | (dxHigh[i] << 8)) << 16) >> 16) / 4,
      dy: (i) => (((dy[i] | (dyHigh[i] << 8)) << 16) >> 16) / 4,
      none: bytes.subarray(start + 7 * vectors),
    }
  }
  function draw() {
    const width = Math.round(canvas.clientWidth * Math.min(devicePixelRatio, 2)),
      height = Math.round((width * 9) / 16)
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width
      canvas.height = height
    }
    out.setTransform(1, 0, 0, 1, 0, 0)
    out.clearRect(0, 0, width, height)
    // A hand on the slider is ahead of the picture.
    if (!video.paused) slider.value = shown + 1
    slider.style.setProperty('--progress', ((slider.value - 1) / 95) * 100 + '%')
    document.getElementById('vl-count').textContent = shown + 1 + ' of 96'
    slider.setAttribute('aria-valuetext', 'Frame ' + (shown + 1) + ' of 96')
    const frame = data?.frames[shown]
    if (!frame) return
    // The picture has 48 × 27 blocks of 16 × 16 pixels.
    const copied = frame.type === 'I' ? 0 : 1 - (frame.end - frame.none) / (48 * 27)
    if (video.paused)
      read.textContent =
        frame.type === 'I'
          ? 'This frame is a keyframe. No block is copied from another frame.'
          : 'This is a ' +
            frame.type +
            '-frame. ' +
            Math.floor(copied * 100) +
            '% of its blocks are copied from other frames.'
    if (view === 'picture') return
    const style = getComputedStyle(root)
    out.scale(width / 768, height / 432)
    out.globalAlpha = view === 'lines' ? 1 : 0.4
    out.fillStyle = style.getPropertyValue('--vl-back')
    out.fillRect(0, 0, 768, 432)
    out.globalAlpha = 0.5
    out.fillStyle = style.getPropertyValue('--vl-none')
    for (let i = frame.none; i < frame.end; i++)
      out.fillRect(data.none[i * 2] * 16 + 1, data.none[i * 2 + 1] * 16 + 1, 14, 14)
    out.lineWidth = Math.max(1, (1.2 * 768) / canvas.clientWidth)
    out.lineCap = 'round'
    for (const later of [0, 4]) {
      out.strokeStyle = out.fillStyle = style.getPropertyValue(later ? '--vl-later' : '--vl-past')
      const lines = new Path2D(),
        dots = new Path2D(),
        specks = new Path2D()
      for (let i = frame.from; i < frame.to; i++) {
        if ((data.kind[i] & 4) !== later) continue
        const x = data.x[i] * 4,
          y = data.y[i] * 4,
          dx = data.dx(i),
          dy = data.dy(i)
        // A block that hardly moved is only a speck.
        if (Math.hypot(dx, dy) < 2) specks.rect(x - 0.5, y - 0.5, 1, 1)
        else {
          lines.moveTo(x, y)
          lines.lineTo(x + dx, y + dy)
          dots.rect(x - 1.25, y - 1.25, 2.5, 2.5)
        }
      }
      out.globalAlpha = 0.4
      out.fill(specks)
      out.globalAlpha = 0.9
      out.stroke(lines)
      out.fill(dots)
    }
  }
  // Only the video knows which frame is on screen.
  if (video.requestVideoFrameCallback) {
    const next = (_, { mediaTime }) => {
      shown = Math.max(0, Math.min(95, Math.round(mediaTime * 24)))
      draw()
      video.requestVideoFrameCallback(next)
    }
    video.requestVideoFrameCallback(next)
  } else
    video.ontimeupdate = () => {
      shown = Math.min(95, Math.floor(video.currentTime * 24))
      draw()
    }
  function go(frame) {
    video.currentTime = (frame + 0.5) / 24
  }
  async function choose(name) {
    scene = name
    data = undefined
    shown = scenes[name][1]
    slider.value = shown + 1
    run.disabled = slider.disabled = true
    read.textContent = ''
    video.removeAttribute('src')
    video.load()
    video.poster = 'frames/' + name + '.jpg'
    video.setAttribute('aria-label', scenes[name][0])
    run.textContent = 'Play'
    draw()
    try {
      const next = await (loaded[name] ??= load(name))
      if (scene !== name) return
      data = next
      video.src = data.clip
      video.preload = 'auto'
      video.playbackRate = video.defaultPlaybackRate = 0.5
      go(shown)
      run.disabled = slider.disabled = false
      draw()
    } catch {
      delete loaded[name]
      if (scene === name)
        read.textContent = 'The clip couldn’t load. Choose its scene to try again.'
    }
  }
  slider.oninput = () => {
    video.pause()
    go(slider.valueAsNumber - 1)
  }
  run.onclick = () => {
    if (video.paused)
      video.play().catch((error) => {
        if (error.name !== 'AbortError') read.textContent = 'The clip couldn’t play here.'
      })
    else video.pause()
  }
  video.onplay = video.onpause = () => {
    run.textContent = video.paused ? 'Play' : 'Pause'
    draw()
  }
  for (const button of choices)
    button.onclick = () => {
      for (const other of button.parentElement.children)
        other.setAttribute('aria-pressed', String(other === button))
      if (button.value in scenes) {
        if (button.value !== scene || !data) choose(button.value)
        return
      }
      view = button.value
      draw()
    }
  new ResizeObserver(draw).observe(canvas)
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) video.pause()
  }).observe(root)
  choose(scene)
})

;(() => {
  const root = document.getElementById('ns-split')
  const find = (s) => root.querySelector(s)
  const audio = find('#ns-audio'),
    subs = find('#ns-subs'),
    video = find('video'),
    caption = find('.caption span'),
    play = find('.playrow button'),
    report = find('#ns-report')
  const clips = [video.getAttribute('src'), 'clips/scene-18.mp4']
  const text = { en: 'Tonight, I stopped at two.', ar: 'هذه الليلة، اكتفيت بنغمتين.', off: '' }
  function showText() {
    caption.textContent = text[subs.value]
    caption.lang = subs.value === 'off' ? '' : subs.value
    caption.hidden = subs.value === 'off'
  }
  let mix = '0',
    generation = 0
  function showTime() {
    find('#ns-time').textContent = (25 + Math.min(4, video.currentTime)).toFixed(1)
  }
  function playNow() {
    const version = generation
    report.textContent = ''
    video.play().catch((e) => {
      if (version === generation && e.name !== 'AbortError')
        report.textContent = 'This clip could not play. You can still switch subtitles.'
    })
  }
  function changeAudio() {
    if (mix === audio.value) return
    const resume = !video.paused && !video.ended,
      when = video.ended ? 0 : video.currentTime
    mix = audio.value
    generation++
    video.src = clips[+mix]
    play.textContent = resume ? 'Pause' : when > 0 ? 'Resume' : 'Play clip'
    showTime()
    if (when > 0) video.currentTime = when
    if (resume) playNow()
  }
  play.addEventListener('click', () => {
    if (video.paused) {
      if (video.ended) video.currentTime = 0
      playNow()
    } else video.pause()
  })
  video.addEventListener('play', () => (play.textContent = 'Pause'))
  video.addEventListener(
    'pause',
    () =>
      (play.textContent = video.ended
        ? 'Replay clip'
        : video.currentTime > 0
          ? 'Resume'
          : 'Play clip'),
  )
  video.addEventListener('ended', () => (play.textContent = 'Replay clip'))
  video.addEventListener('timeupdate', showTime)
  video.addEventListener('error', () => {
    report.textContent = 'This clip could not play. You can still switch subtitles.'
  })
  audio.addEventListener('change', changeAudio)
  subs.addEventListener('change', showText)
  showText()
  changeAudio()
})()

;(() => {
  const root = document.getElementById('beam-box-lab'),
    q = (s) => root.querySelector(s),
    all = (s) => Array.from(root.querySelectorAll(s))
  const ids = ['V1', 'A1', 'A2', 'S1', 'V2', 'A3', 'V3', 'A4', 'V4']
  const movie = q('.mix'),
    end = ids.map((id) => {
      const type = id[0].toLowerCase(),
        p = document.createElement('span')
      p.className = 'p ' + type
      p.dataset.packet = id
      p.textContent = id
      movie.append(p)
      const other = p.cloneNode(true)
      q('.outlet.' + type + ' .row').append(other)
      return other
    })
  const svgNS = 'http://www.w3.org/2000/svg'
  for (const arrow of all('.arrow')) {
    const s = document.createElementNS(svgNS, 'svg'),
      p = document.createElementNS(svgNS, 'path')
    s.setAttribute('width', 12)
    s.setAttribute('height', 33)
    s.setAttribute('aria-hidden', 'true')
    p.setAttribute('d', 'M6 2 V30 m-5 -6 5 6 5 -6')
    p.setAttribute('stroke', 'currentColor')
    p.setAttribute('fill', 'none')
    p.setAttribute('stroke-width', '1.5')
    s.append(p)
    arrow.prepend(s)
  }
  function lines() {
    const rect = q('.routes').getBoundingClientRect(),
      mid = rect.width / 2
    all('.routes path').forEach((p, i) => {
      const lane = all('.outlet')[i].getBoundingClientRect(),
        x = lane.left - rect.left + lane.width / 2
      const start = i === 1 ? mid : i === 0 ? mid - 15 : mid + 15
      p.setAttribute(
        'd',
        'M' +
          start +
          ' 3 V14 Q' +
          start +
          ' 26 ' +
          (start + (x - start) / 3) +
          ' 26 H' +
          (x + (start - x) / 6) +
          ' Q' +
          x +
          ' 26 ' +
          x +
          ' 38 V49 m-5 -5 5 5 5 -5',
      )
    })
  }
  new ResizeObserver(lines).observe(root)
  lines()
  const amps = [
    30.2, 22.0, 16.1, 21.9, 19.3, 24.6, 17.7, 22.7, 19.9, 23.5, 23.2, 21.9, 21.0, 17.2, 20.2, 16.2,
    19.7, 18.0, 24.7, 23.8, 24.0, 31.2, 26.3, 26.3, 25.7, 25.7, 25.1, 18.9, 35.0, 21.5, 20.0, 15.6,
    23.0, 17.4, 29.3, 19.9, 25.2, 34.5, 16.0, 18.2, 20.0, 13.3, 13.0, 20.5, 16.9, 14.8, 25.0, 21.8,
    16.7, 26.9, 34.0, 21.8, 15.4, 20.6, 21.9, 34.0, 20.8, 18.5, 20.9, 19.8, 20.8, 28.2, 26.9, 30.6,
    25.7,
  ]
  q('.outcome svg path').setAttribute(
    'd',
    amps.map((v, i) => 'M' + (i * 3 + 2) + ' ' + (40 - v) + 'v' + 2 * v).join(' '),
  )
  const button = q('button'),
    status = q('[role="status"]'),
    decoder = q('.outlet.a .arrow')
  button.onclick = async () => {
    if (button.getAttribute('aria-disabled') === 'true') return
    button.setAttribute('aria-disabled', 'true')
    status.textContent = 'The demuxer is sorting packets by track.'
    try {
      const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches
      const runs = []
      if (!reduced && typeof button.animate === 'function') {
        // Keep A2 in view longer than its neighbors. It joins the audio row,
        // then moves down to the decoder before the samples appear.
        const target = decoder.querySelector('svg').getBoundingClientRect()
        end.forEach((p, i) => {
          const a = movie.children[i].getBoundingClientRect(),
            b = p.getBoundingClientRect()
          const moveTo = (r) =>
            'translate(' +
            (r.left - b.left + (r.width - b.width) / 2) +
            'px,' +
            (r.top - b.top + (r.height - b.height) / 2) +
            'px)'
          const start = { transform: moveTo(a), opacity: 0 },
            home = { transform: 'translate(0,0)', opacity: 1 }
          if (ids[i] === 'A2') {
            runs.push(
              p.animate(
                [
                  start,
                  { transform: moveTo(a), opacity: 1, offset: 0.06 },
                  { ...home, offset: 0.5 },
                  { ...home, offset: 0.7 },
                  { transform: moveTo(target) + ' scale(.65)', opacity: 1, offset: 0.92 },
                  { transform: moveTo(target) + ' scale(.4)', opacity: 0 },
                ],
                { duration: 2080, delay: 260, fill: 'backwards' },
              ),
            )
          } else {
            runs.push(
              p.animate([start, { opacity: 1, offset: 0.16 }, home], {
                duration: 620,
                delay: 145 * i,
                fill: 'backwards',
                easing: 'ease-in-out',
              }),
            )
          }
        })
        all('.outcome').forEach((el) =>
          runs.push(
            el.animate([{ opacity: 0 }, { opacity: 1 }], {
              duration: 350,
              delay: 2360,
              fill: 'backwards',
            }),
          ),
        )
        const tint = getComputedStyle(end[ids.indexOf('A1')]).backgroundColor
        runs.push(
          decoder.animate(
            [
              { backgroundColor: 'transparent' },
              { backgroundColor: tint, offset: 0.3 },
              { backgroundColor: tint, offset: 0.8 },
              { backgroundColor: 'transparent' },
            ],
            { delay: 2030, duration: 1080 },
          ),
        )
        await Promise.allSettled(runs.map((animation) => animation.finished))
      }
      decoder.style.color = 'var(--ink)'
      status.textContent =
        'A2 goes to the AAC decoder. The video and subtitle packets go to their own decoders.'
    } finally {
      button.removeAttribute('aria-disabled')
    }
  }
})()

;(() => {
  const root = document.getElementById('beam-clock-lab'),
    q = (s) => root.querySelector(s),
    v = q('video'),
    play = q('#bc-play'),
    choices = Array.from(root.querySelectorAll('button[value]'))
  const clips = [v.getAttribute('src'), 'clips/scene-19.mp4', 'clips/scene-20.mp4']
  const peaks = [
    0.5, 0.4, 0.4, 0.5, 0.4, 0.4, 0.4, 0.4, 0.4, 0.3, 0.4, 0.3, 0.4, 0.3, 0.3, 0.4, 0.3, 0.3, 0.3,
    0.3, 0.3, 0.3, 0.3, 0.3, 0.3, 0.3, 0.4, 0.3, 0.4, 0.4, 0.3, 0.4, 0.4, 0.3, 0.3, 0.3, 0.3, 0.3,
    0.3, 0.3, 0.4, 0.3, 0.3, 0.3, 0.3, 0.2, 0.3, 0.3, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2,
    0.2, 0.3, 0.2, 0.2, 0.2, 0.3, 0.2, 0.2, 0.2, 0.2, 0.3, 0.2, 0.2, 0.2, 0.2, 0.2, 0.3, 0.3, 0.2,
    0.3, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.1, 0.2, 0.2, 0.3, 0.2, 0.3, 0.2, 0.3, 0.2, 0.2,
    0.2, 0.2, 0.2, 0.2, 0.2, 0.3, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.1, 0.2,
    0.1, 0.2, 0.2, 0.2, 0.2, 0.2, 0.1, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2,
    0.2, 0.1, 0.2, 0.2, 0.2, 0.2, 0.1, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 24.4, 23.9,
    24.8, 26.0, 21.1, 11.3, 16.7, 20.9, 22.8, 21.3, 21.7, 22.2, 24.3, 22.3, 20.7, 19.8, 18.7, 17.6,
    16.7, 17.0, 16.6, 17.5, 17.7, 16.3, 13.8, 13.1, 11.7, 10.7, 9.7, 9.5, 10.9, 14.6, 16.8, 16.5,
    14.3, 10.2, 17.7, 18.3, 9.4, 15.4, 14.5, 11.7, 15.9, 15.3, 15.8, 15.3, 13.0, 6.8, 8.9, 9.8, 7.3,
    7.8, 9.7, 11.6, 12.0, 10.2, 12.5, 13.0, 12.6, 12.1, 14.2, 14.1, 11.6, 7.8, 6.8, 6.5, 8.0, 7.8,
    9.5, 9.7, 7.6, 6.5, 6.4, 6.6, 8.5, 11.1, 14.9, 16.5, 16.5, 15.6, 15.8, 15.5, 12.5, 9.3, 6.9,
    4.3, 4.7, 5.9, 6.2, 6.1, 5.1, 5.1, 7.7, 9.1, 10.7, 12.0, 14.0, 15.1, 15.2, 14.7, 15.0, 13.1,
    10.8, 7.3, 5.8, 5.1, 5.2, 4.9, 3.8, 5.2, 6.5, 8.4, 9.0, 7.4, 4.8, 7.7, 8.8, 8.6, 6.0, 6.3, 6.1,
    5.6, 5.9, 6.5, 6.4, 4.8, 4.9, 4.7, 5.2, 4.9, 4.9, 4.0, 3.9, 3.9, 4.9, 4.4, 4.0, 3.6, 4.5, 2.8,
    3.9, 3.2, 3.2, 3.2, 2.8, 3.2, 2.4, 3.5, 2.4, 3.7, 3.3, 2.5, 2.4, 1.8, 2.0, 2.7, 2.5, 3.2, 2.6,
    2.7, 3.3, 2.1, 3.1, 3.0, 2.9, 2.7, 2.7, 3.0, 3.0, 2.4, 2.6, 3.5, 3.1, 2.7, 3.0, 3.7, 2.5, 2.4,
    2.7, 2.9, 2.9, 2.2, 3.7, 1.8, 1.6, 1.9, 2.2, 2.8, 3.0, 2.6, 2.4, 3.1, 2.2, 1.8, 2.0, 1.8, 1.8,
    2.5, 2.3, 2.0, 2.3, 2.6, 3.2, 1.8, 2.0, 2.3, 2.0, 2.1, 2.3, 2.4, 2.6, 1.9, 2.7, 2.5, 3.1, 2.7,
    2.2, 1.6, 2.4, 2.1, 3.1, 2.7, 1.7, 2.1, 2.0, 2.6, 1.8, 2.7, 2.5, 3.2, 1.8, 2.7, 2.4, 2.5, 2.0,
    2.2, 2.0, 1.5, 1.5, 1.6, 2.0, 1.7, 2.5, 2.0, 1.9, 2.6, 1.9, 2.2, 2.2, 2.0,
  ]
  const up = peaks.map((a, i) => i + ',' + (28 - a)),
    down = peaks.map((a, i) => i + ',' + (28 + a)).reverse()
  q('.wave path').setAttribute('d', 'M' + up.concat(down).join(' L') + 'Z')
  const guesses = q('#bc-guesses'),
    challenge = q('#bc-mystery'),
    result = q('#bc-result'),
    prompt = result.textContent
  const delays = [0, 0.5, -0.5],
    explanations = [
      'The bell and flash are in sync at 31.5 s.',
      'The bell is 0.5 s late. It rings at 32.0 s.',
      'The bell is 0.5 s early. It rings at 31.0 s.',
    ]
  let mix = -1,
    timer = 0,
    version = 0,
    blind = false,
    previous = 0
  function draw() {
    const t = Math.max(0, Math.min(4, v.currentTime || 0))
    q('.cursor').style.left = t * 25 + '%'
    q('#bc-time').textContent = (30 + t).toFixed(2) + ' s'
    q('.sub').hidden = t < 2.475
  }
  function animate() {
    draw()
    if (!v.paused && !v.ended) timer = requestAnimationFrame(animate)
  }
  function updateButton() {
    play.textContent =
      !v.paused && !v.ended
        ? 'Pause'
        : v.ended
          ? 'Replay'
          : v.currentTime > 0
            ? 'Resume'
            : 'Play clip'
  }
  function fail() {
    if (blind) leaveRound()
    q('#bc-error').textContent = 'This clip could not play. Use the markers to compare times.'
    updateButton()
  }
  function start() {
    q('#bc-error').textContent = ''
    const id = version
    v.play().catch((e) => {
      if (id === version && e.name !== 'AbortError') fail()
    })
  }
  function answerShown() {
    const offset = delays[mix]
    choices.forEach((b) => b.setAttribute('aria-pressed', String(+b.value === mix)))
    q('.tracks').style.setProperty('--bell', 37.5 + 25 * offset + '%')
    q('.bell').textContent = 'Bell · ' + (31.5 + offset).toFixed(1) + ' s'
    q('.wave path').setAttribute('transform', 'translate(' + 100 * offset + ' 0)')
  }
  function setMix(n) {
    v.pause()
    version++
    if (mix < 0 && n === 0) mix = 0
    else if (n === mix) v.currentTime = 0
    else {
      mix = n
      v.src = clips[n]
      v.querySelector('track').src =
        'data:text/vtt;base64,' +
        [
          'V0VCVlRUCgowMDowMDowMC4wMDAgLS0+IDAwOjAwOjAxLjUwMApbV2F2ZXNdCgowMDowMDowMS41MDAgLS0+IDAwOjAwOjAyLjQ3NQpbQSBiZWxsIHJpbmdzXQoKMDA6MDA6MDIuNDc1IC0tPiAwMDowMDowNC4wMDAKU29tZW9uZSBvdXQgdGhlcmUga25ldyB0aGUgdGhpcmQuCgo=',
          'V0VCVlRUCgowMDowMDowMC41MDAgLS0+IDAwOjAwOjAyLjAwMApbV2F2ZXNdCgowMDowMDowMi4wMDAgLS0+IDAwOjAwOjAyLjQ3NQpbQSBiZWxsIHJpbmdzXQoKMDA6MDA6MDIuNDc1IC0tPiAwMDowMDowNC4wMDAKU29tZW9uZSBvdXQgdGhlcmUga25ldyB0aGUgdGhpcmQuCgo=',
          'V0VCVlRUCgowMDowMDowMC4wMDAgLS0+IDAwOjAwOjAxLjAwMApbV2F2ZXNdCgowMDowMDowMS4wMDAgLS0+IDAwOjAwOjAyLjQ3NQpbQSBiZWxsIHJpbmdzXQoKMDA6MDA6MDIuNDc1IC0tPiAwMDowMDowNC4wMDAKU29tZW9uZSBvdXQgdGhlcmUga25ldyB0aGUgdGhpcmQuCgo=',
        ][n]
    }
    if (!blind) answerShown()
    draw()
    updateButton()
  }
  function conceal(on) {
    blind = on
    guesses.hidden = !on
    for (const id of ['#bc-timeline', '#bc-options', '#bc-time']) q(id).hidden = on
    q('#bc-status').textContent = ''
  }
  function leaveRound() {
    conceal(false)
    setMix(previous)
    challenge.textContent = 'Test your timing'
    result.textContent = prompt
  }
  challenge.addEventListener('click', () => {
    if (blind) {
      leaveRound()
      return
    }
    previous = mix
    conceal(true)
    choices.forEach((b) => b.setAttribute('aria-pressed', 'false'))
    result.textContent = 'You can replay the clip before you answer.'
    challenge.textContent = 'Back to timeline'
    setMix(Math.floor(Math.random() * clips.length))
    start()
    guesses.querySelector('button').focus()
  })
  guesses.querySelectorAll('button').forEach((b) =>
    b.addEventListener('click', () => {
      if (!blind) return
      const correct = +b.dataset.guess === mix
      conceal(false)
      answerShown()
      result.textContent =
        (correct ? 'Correct. ' : 'You chose “' + b.textContent + '”. ') + explanations[mix]
      challenge.textContent = 'Test again'
      challenge.focus()
    }),
  )
  play.addEventListener('click', () => {
    if (v.paused || v.ended) {
      if (v.ended) v.currentTime = 0
      start()
    } else v.pause()
  })
  v.addEventListener('play', () => {
    updateButton()
    cancelAnimationFrame(timer)
    animate()
  })
  v.addEventListener('pause', () => {
    if (v.paused) cancelAnimationFrame(timer)
    updateButton()
    draw()
  })
  v.addEventListener('ended', () => {
    updateButton()
    draw()
  })
  v.addEventListener('timeupdate', draw)
  v.addEventListener('error', fail)
  choices.forEach((b) =>
    b.addEventListener('click', () => {
      if (blind || mix === +b.value) return
      const wasPlaying = !v.paused && !v.ended
      setMix(+b.value)
      result.textContent = prompt
      challenge.textContent = 'Test your timing'
      q('#bc-status').textContent = explanations[mix]
      if (wasPlaying) start()
    }),
  )
  setMix(0)
})()
;(() => {
  const lab = document.getElementById('fit-lab')
  const visible = lab.querySelector('#fit-visible')
  const feedback = lab.querySelector('#fit-explain')
  const widths = { wide: 1, square: 9 / 16, phone: (9 / 16) ** 2 }
  function render() {
    const { screen, mode } = lab.dataset
    const portion = mode === 'fill' ? widths[screen] : 1
    lab.style.setProperty('--fit-portion', portion * 100 + '%')
    visible.textContent = Math.round(portion * 100) + '% visible'
    const text = {
      fit: 'Fit keeps the whole picture in proportion. Black bars fill the space above and below it.',
      fill:
        screen === 'phone'
          ? 'Fill crops both sides. Only the middle 32% of the image is visible, so the tower is out of view.'
          : 'Fill crops both sides. The middle 56% of the image remains visible, including the tower.',
      stretch:
        'Stretch squeezes the whole picture into the screen. The round planet becomes a tall oval.',
    }
    feedback.textContent =
      screen === 'wide'
        ? 'The screen and the video have the same shape. All three settings give you the same picture.'
        : text[mode]
  }
  for (const [attribute, state] of [
    ['shape', 'screen'],
    ['sizing', 'mode'],
  ]) {
    const choices = lab.querySelectorAll('[data-' + attribute + ']')
    for (const button of choices) {
      button.addEventListener('click', () => {
        lab.dataset[state] = button.dataset[attribute]
        for (const choice of choices) choice.setAttribute('aria-pressed', String(choice === button))
        render()
      })
    }
  }
  render()
})()
;(() => {
  const slider = document.getElementById('quality-wipe')
  if (!slider) return
  const frame = slider.closest('.q-frame')
  function reveal() {
    const low = slider.valueAsNumber
    frame.style.setProperty('--wipe', low + '%')
    slider.setAttribute(
      'aria-valuetext',
      low +
        '% of the image shows the lower bitrate version, ' +
        (100 - low) +
        '% shows the higher bitrate version',
    )
  }
  slider.addEventListener('input', reveal)
  reveal()
})()
;(() => {
  const preparePlayer = () => import('/sdk/index.js')
  const clip = (name) => 'clips/' + name + '.mp4'

  const panel = document.querySelector('.player-comparison')
  const $ = (id) => document.getElementById('pc-' + id)
  const surface = $('surface'),
    message = $('status'),
    progress = $('progress'),
    blank = $('no-picture')
  const buttons = [$('native'), $('play')]
  const samples = {
    'h264-aac': [
      'H.264 + AAC',
      'In our test, all four players used Chromium’s decoders for both tracks.',
    ],
    'h264-ac3': [
      'H.264 + AC-3',
      'In our test, only XVP played the AC-3 sound. Chromium decoded the picture.',
    ],
    'part2-aac': [
      'MPEG-4 Part 2 + AAC',
      'In our test, only XVP showed the picture. Chromium decoded the AAC sound.',
    ],
    'part2-ac3': [
      'MPEG-4 Part 2 + AC-3',
      'In our test, Chromium couldn’t decode either track. Only XVP played them.',
    ],
  }
  const decoders = {
    WebCodecs: 'Your browser decoded both tracks.',
    'WebCodecs + WASM audio': 'Your browser decoded video. FFmpeg decoded audio.',
    'WASM video + WebCodecs': 'FFmpeg decoded video. Your browser decoded audio.',
    'XVP video + WebCodecs': 'XVP decoded video. Your browser decoded audio.',
    'XVP video + XVP audio': 'XVP decoded both tracks.',
    'XVP video + WASM audio': 'XVP decoded video. FFmpeg decoded audio.',
    'WebCodecs + XVP audio': 'Your browser decoded video. XVP decoded audio.',
    'FFmpeg · WASM': 'FFmpeg decoded both tracks.',
  }
  const play =
    '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 2q0-1.6 1.4-.8l10.1 6q1.2.8 0 1.6l-10.1 6Q3 15.6 3 14Z"/></svg>'
  const stop =
    '<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="1.5"/></svg>'
  let selected, run
  const hint = 'Watch for the flash and listen for the bell.'
  const tag = (b, active) => {
    const text = active ? 'Stop' : b === $('play') ? 'Play with XVP' : 'Play in browser'
    b.innerHTML = (active ? stop : play) + text
    b.setAttribute('aria-label', active ? 'Stop ' + b.dataset.label + ' playback' : text)
  }
  function showEmpty(text) {
    blank.hidden = !text
    blank.textContent = text || ''
  }
  function release(text = hint) {
    const old = run
    run = null
    if (old) {
      clearTimeout(old.timeout)
      old.off?.()
      old.player?.destroy()
      if (old.native) {
        old.native.pause()
        old.native.removeAttribute('src')
        old.native.load()
      }
    }
    surface.replaceChildren()
    showEmpty()
    buttons.forEach((b) => tag(b, false))
    progress.style.transform = 'scaleX(0)'
    message.textContent = text
    panel.dataset.mode = 'idle'
  }
  function choose() {
    release()
    selected = panel.querySelector('input:checked').value
    $('name').textContent = samples[selected][0]
    $('why').textContent = samples[selected][1]
    const save = $('save')
    save.href = clip(selected)
    save.download = 'night-signal-' + selected + '.mp4'
    save.querySelector('span').textContent = 'Save ' + samples[selected][0] + ' as MP4'
  }
  function advance(item, time) {
    if (item !== run) return
    if (time > 0.02) clearTimeout(item.timeout)
    progress.style.transform = 'scaleX(' + Math.min(1, time / 4) + ')'
  }
  function finish(item, text) {
    if (item !== run || item.done) return
    item.done = true
    clearTimeout(item.timeout)
    advance(item, 4)
    tag(item.button, false)
    panel.dataset.mode = 'ended'
    message.textContent = text
    item.off?.()
    if (item.player) {
      // Keep just the last picture after the decoder workers have finished.
      const last = surface.querySelector('canvas'),
        copy = document.createElement('canvas')
      if (last && last.width) {
        copy.width = last.width
        copy.height = last.height
        copy.getContext('2d').drawImage(last, 0, 0)
      }
      item.player.destroy()
      item.player = null
      surface.replaceChildren(copy)
    }
  }
  function failed(item) {
    if (item !== run || item.done) return
    const isXvp = item.button === $('play')
    release(
      isXvp
        ? 'XVP couldn’t start here. Try a current desktop browser.'
        : 'Your browser couldn’t play this file. Try XVP with the same MP4.',
    )
    showEmpty(isXvp ? 'XVP unavailable' : 'Playback failed')
    panel.dataset.mode = 'error'
  }
  function native(item, url) {
    const video = (item.native = document.createElement('video'))
    video.playsInline = true
    video.setAttribute('aria-label', 'The sample in this browser')
    const track = document.createElement('track')
    track.kind = 'captions'
    track.label = 'English'
    track.srclang = 'en'
    track.src = document.querySelector('#repair-clip track').src
    video.append(track)
    surface.append(video)
    video.onloadedmetadata = () => {
      if (run === item && !video.videoWidth) showEmpty('Audio only')
    }
    video.onplaying = () => {
      if (run !== item) return
      message.textContent = video.videoWidth
        ? 'Playing in your browser. Can you hear the bell?'
        : 'Your browser is playing the soundtrack without a picture.'
    }
    video.ontimeupdate = () => advance(item, video.currentTime)
    video.onended = () => {
      const outcome = !video.videoWidth
        ? 'Your browser played audio only.'
        : video.webkitAudioDecodedByteCount === 0
          ? 'Your browser played the picture without sound.'
          : 'Browser playback finished. Try the same file with XVP.'
      finish(item, outcome)
    }
    video.onerror = () => failed(item)
    video.src = url
    video.play().catch(() => failed(item))
  }
  async function xvp(item, bytes) {
    const sdk = await preparePlayer()
    if (run !== item) return
    const mount = document.createElement('div')
    mount.id = 'pc-screen'
    surface.append(mount)
    const player = await sdk.createPlayer(mount)
    if (run !== item) {
      player.destroy()
      return
    }
    item.player = player
    item.off = player.subscribe((state) => {
      if (run !== item || item.done) return
      advance(item, state.currentTime)
      if (state.state === 'error') {
        queueMicrotask(() => failed(item))
        return
      }
      const report = decoders[state.decoder] || 'XVP played the selected file.'
      if (state.state === 'playing' && item.decoder !== state.decoder) {
        item.decoder = state.decoder
        message.textContent = report
      }
      if (state.state === 'ended') queueMicrotask(() => finish(item, report))
    })
    // Read the same MP4 bytes in bounded ranges. A local file may have no origin in a worker.
    await player.open(
      { size: bytes.length, read: (from, length) => bytes.subarray(from, from + length) },
      { protocol: 'file' },
    )
    if (run === item) player.play()
  }
  function start(button) {
    if (run?.button === button && !run.done) {
      release('Playback stopped.')
      return
    }
    release()
    for (const video of document.querySelectorAll('video')) video.pause()
    const loop = document.querySelector('#bm-run')
    if (loop?.textContent === 'Pause') loop.click()
    const item = (run = { button })
    tag(button, true)
    panel.dataset.mode = button === $('play') ? 'xvp' : 'browser'
    message.textContent = 'Opening the selected file…'
    item.timeout = setTimeout(() => failed(item), 10000)
    if (button === $('native')) {
      native(item, clip(selected))
      return
    }
    fetch(clip(selected))
      .then(async (response) => {
        if (!response.ok) throw Error('Clip unavailable')
        const data = new Uint8Array(await response.arrayBuffer())
        if (run === item) await xvp(item, data)
      })
      .catch(() => failed(item))
  }
  buttons.forEach((button) => (button.onclick = () => start(button)))
  panel.querySelector('tbody').addEventListener('change', choose)
  panel.querySelector('tbody').addEventListener('click', (e) => {
    if (e.target.closest('label')) return
    e.target.closest('tr')?.querySelector('input').click()
  })
  document.addEventListener(
    'play',
    (event) => {
      if (run && event.target !== run.native && !surface.contains(event.target)) release()
    },
    true,
  )
  new IntersectionObserver((entries) => {
    if (!entries[0].isIntersecting && run && !run.done) release('Playback stopped.')
  }).observe(surface)
  window.addEventListener('pagehide', () => release())
  document.addEventListener('visibilitychange', () => {
    if (document.hidden && run && !run.done) release('Playback stopped.')
  })
  choose()
})()
;(() => {
  const figure = document.getElementById('xvp-platforms')
  const choices = [...figure.querySelectorAll('button')]
  const fields = ['decode', 'picture', 'audio', 'sound', 'play', 'note'].map((id) =>
    figure.querySelector('#xp-' + id),
  )
  // One representative path per example. The device supports the video codec
  // in all three examples. The HLS example uses compatible audio and video.
  const routes = {
    web: {
      mp4: [
        'WebCodecs',
        'Canvas',
        'WebCodecs',
        'Web Audio',
        'Web Audio',
        'XVP uses the audio clock to decide when to draw each picture on the canvas.',
      ],
      hls: [
        'Browser',
        'Video element',
        'Browser',
        'Video element',
        'Browser video element',
        'In this example, XVP chooses the next segment to download. The browser keeps picture and sound together.',
      ],
      audio: [
        'WebCodecs',
        'Canvas',
        'XVP or FFmpeg',
        'Web Audio',
        'Web Audio',
        'Only the audio decoder changes. XVP decodes AC-3 itself and leaves rarer formats, such as DTS, to FFmpeg.',
      ],
    },
    apple: {
      mp4: [
        'Apple codecs',
        'AVPlayer',
        'Apple codecs',
        'AVPlayer',
        'AVPlayer',
        'On iPhone, iPad, Mac and Apple TV, XVP can hand a compatible file to Apple’s player.',
      ],
      hls: [
        'Apple codecs',
        'AVPlayer',
        'Apple codecs',
        'AVPlayer',
        'AVPlayer',
        'AVPlayer also manages the stream. It chooses which quality to download as the connection changes.',
      ],
      audio: [
        'VideoToolbox',
        'Apple display layer',
        'FFmpeg',
        'Apple audio renderer',
        'Apple render synchronizer',
        'XVP reopens the file with its own reader. Apple can still decode the video while FFmpeg handles the sound.',
      ],
    },
    android: {
      mp4: [
        'MediaCodec',
        'Video surface',
        'MediaCodec',
        'AudioTrack',
        'AudioTrack',
        'XVP reads the file itself. It asks Android what is heard right now and gives each picture its time.',
      ],
      hls: [
        'MediaCodec',
        'Video surface',
        'MediaCodec',
        'AudioTrack',
        'AudioTrack',
        'XVP chooses the stream quality and requests the next segments. The code that decides is the same as on the web.',
      ],
      audio: [
        'MediaCodec',
        'Video surface',
        'XVP or FFmpeg',
        'AudioTrack',
        'AudioTrack',
        'Only the audio decoder changes. XVP decodes AC-3 itself. Rarer formats, such as DTS, need the add-on with FFmpeg.',
      ],
    },
  }
  let platform = 'web',
    situation = 'mp4'
  function update() {
    for (const button of choices) {
      const current = button.dataset.platform === platform || button.dataset.situation === situation
      button.setAttribute('aria-pressed', String(current))
    }
    const route = routes[platform][situation]
    fields.forEach((element, index) => {
      if (element.textContent !== route[index]) element.textContent = route[index]
      element.classList.toggle('xp-software', route[index].endsWith('FFmpeg'))
    })
  }
  for (const button of choices)
    button.addEventListener('click', () => {
      platform = button.dataset.platform ?? platform
      situation = button.dataset.situation ?? situation
      update()
    })
  update()
})()
;(() => {
  const $ = (s) => document.querySelector(s),
    frames = [
      'frames/seek-21.jpg',
      'frames/seek-22.jpg',
      'frames/seek-23.jpg',
      'frames/seek-24.jpg',
      'frames/seek-25.jpg',
      'frames/seek-26.jpg',
      'frames/seek-27.jpg',
      'frames/seek-28.jpg',
      'frames/seek-29.jpg',
      'frames/seek-30.jpg',
      'frames/seek-31.jpg',
      'frames/seek-32.jpg',
      'frames/seek-33.jpg',
      'frames/seek-34.jpg',
      'frames/seek-35.jpg',
      'frames/seek-36.jpg',
      'frames/seek-37.jpg',
      'frames/seek-38.jpg',
      'frames/seek-39.jpg',
      'frames/seek-40.jpg',
      'frames/seek-41.jpg',
      'frames/seek-42.jpg',
      'frames/seek-43.jpg',
      'frames/seek-44.jpg',
      'frames/seek-45.jpg',
      'frames/seek-46.jpg',
      'frames/seek-47.jpg',
      'frames/seek-48.jpg',
      'frames/seek-49.jpg',
      'frames/seek-50.jpg',
      'frames/seek-51.jpg',
      'frames/seek-52.jpg',
      'frames/seek-53.jpg',
      'frames/seek-54.jpg',
      'frames/seek-55.jpg',
      'frames/seek-56.jpg',
      'frames/seek-57.jpg',
      'frames/seek-58.jpg',
      'frames/seek-59.jpg',
      'frames/seek-60.jpg',
      'frames/seek-61.jpg',
      'frames/seek-62.jpg',
      'frames/seek-63.jpg',
      'frames/seek-64.jpg',
      'frames/seek-65.jpg',
      'frames/seek-66.jpg',
      'frames/seek-67.jpg',
      'frames/seek-68.jpg',
      'frames/seek-69.jpg',
      'frames/seek-70.jpg',
      'frames/seek-71.jpg',
      'frames/seek-72.jpg',
      'frames/seek-73.jpg',
      'frames/seek-74.jpg',
      'frames/seek-75.jpg',
      'frames/seek-76.jpg',
      'frames/seek-77.jpg',
      'frames/seek-78.jpg',
      'frames/seek-79.jpg',
      'frames/seek-80.jpg',
      'frames/seek-81.jpg',
      'frames/seek-82.jpg',
      'frames/seek-83.jpg',
      'frames/seek-84.jpg',
      'frames/seek-85.jpg',
      'frames/seek-86.jpg',
      'frames/seek-87.jpg',
      'frames/seek-88.jpg',
      'frames/seek-89.jpg',
      'frames/seek-90.jpg',
      'frames/seek-91.jpg',
      'frames/seek-92.jpg',
      'frames/seek-93.jpg',
      'frames/seek-94.jpg',
      'frames/seek-95.jpg',
      'frames/seek-96.jpg',
      'frames/seek-97.jpg',
      'frames/seek-98.jpg',
      'frames/seek-99.jpg',
      'frames/seek-100.jpg',
      'frames/seek-101.jpg',
      'frames/seek-102.jpg',
      'frames/seek-103.jpg',
      'frames/seek-104.jpg',
      'frames/seek-105.jpg',
      'frames/seek-106.jpg',
      'frames/seek-107.jpg',
      'frames/seek-108.jpg',
      'frames/seek-109.jpg',
      'frames/seek-110.jpg',
      'frames/seek-111.jpg',
      'frames/seek-112.jpg',
      'frames/seek-113.jpg',
      'frames/seek-114.jpg',
      'frames/seek-115.jpg',
      'frames/seek-116.jpg',
      'frames/seek-117.jpg',
    ]
  const ms = (i) => 24000 + Math.round((i * 1000) / 24),
    stamp = (t) => (t / 1000).toFixed(3) + ' s'
  const reduced = matchMedia('(prefers-reduced-motion: reduce)')
  const show = (el, i) => {
    if (el.dataset.index !== String(i)) {
      el.src = frames[i]
      el.dataset.index = i
    }
  }
  const slider = $('#seek-slider'),
    seekRun = $('#seek-run'),
    image = $('#seek-picture')
  let timer = 0,
    step = 0
  function preview(i) {
    show(image, i)
    $('#seek-stamp').textContent = stamp(ms(i))
    $('#seek-head').style.left = (i / 96) * 100 + '%'
  }
  function resetSeek() {
    clearInterval(timer)
    timer = 0
    const n = slider.valueAsNumber,
      distance = n % 48,
      first = n - distance
    preview(n)
    $('#seek-target').textContent = stamp(ms(n))
    slider.setAttribute('aria-valuetext', stamp(ms(n)))
    if (
      (n === 0 && document.activeElement === $('#seek-back')) ||
      (n === 96 && document.activeElement === $('#seek-forward'))
    )
      slider.focus({ preventScroll: true })
    $('#seek-back').disabled = n === 0
    $('#seek-forward').disabled = n === 96
    $('#seek-span').style.left = (first / 96) * 100 + '%'
    $('#seek-span').style.width = (distance / 96) * 100 + '%'
    $('#seek-answer').textContent = distance
      ? 'The player starts at the ' +
        ms(first) / 1000 +
        ' s keyframe. The target is ' +
        distance +
        (distance === 1 ? ' frame' : ' frames') +
        ' later.'
      : 'The target is a keyframe. The player can start at ' + ms(n) / 1000 + ' s.'
    seekRun.textContent = 'Show the jump'
  }
  slider.oninput = resetSeek
  $('#seek-back').onclick = () => {
    slider.stepDown()
    resetSeek()
  }
  $('#seek-forward').onclick = () => {
    slider.stepUp()
    resetSeek()
  }
  seekRun.onclick = () => {
    const n = slider.valueAsNumber,
      first = n - (n % 48),
      answer = $('#seek-answer')
    if (timer) {
      resetSeek()
      return
    }
    if (n === first) {
      answer.textContent =
        'The player starts directly at ' +
        ms(n) / 1000 +
        ' s. This frame can be decoded on its own.'
      return
    }
    function done() {
      clearInterval(timer)
      timer = 0
      preview(n)
      answer.textContent =
        'From ' +
        ms(first) / 1000 +
        ' s to ' +
        stamp(ms(n)) +
        ', the player moves forward ' +
        (n - first) +
        (n - first === 1 ? ' frame' : ' frames') +
        ' from the keyframe.'
      seekRun.textContent = 'Show the jump'
    }
    if (reduced.matches) {
      done()
      return
    }
    step = first
    preview(first)
    seekRun.textContent = 'Skip to target'
    answer.textContent =
      'Starting at the ' + ms(first) / 1000 + ' s keyframe and moving to ' + stamp(ms(n)) + '…'
    timer = setInterval(() => {
      if (++step >= n) done()
      else preview(step)
    }, 65)
  }
  resetSeek()

  // Actual XVP timing and recovery. No streaming, decoding or network traffic in these exercises.
  let core
  try {
    const bytes = Uint8Array.from(
      atob(
        'AGFzbQEAAAABSAxgA39/fwF/YAJ/fwF/YAJ/fwBgBH9/f38Bf2AFf35/fn8AYAN/f34AYAAAYAN/f38AYAF/AGAEf39/fwBgAX8Bf2ADf35/AAMyMQMEAAUFAgACAgYCBwEIAwIHBgkGCgICAggICAgBAgIHCQgCAAEAAgIBAgICAgILBAIEBQFwARERBQMBABEGCQF/AUGAgMAACwcuBAZtZW1vcnkCAAZkZWNpZGUAAAdyZWNvdmVyAAIOc2VsZWN0X2RlY29kZXIABgkWAQBBAQsQDCEjJCUoKSorGhwdHhUWIgrocjHVAgIEfwJ+I4CAgIAAQRBrIgQkgICAgABBACAAQQAgAEEAShsiBSAFQegHbiIGQegHbGsiB0HAhD1sIAdBAEcgAEHnh4D0A0ogBUGAgICMfGpB6AdJGyIAGyEFQoCAwAAgBq0gABshCAJAAkAgAkEATg0AQX8hBgwBCyACIAJB6AduIgBB6Adsa0HAhD1sIQYgAK0hCQsgBEIAQQBCAEEAEIGAgIAAIAQgCCAFQgBBABCBgICAACAEKQMAIQggBCgCCCECIAFBACABQQBKGyIFQegHbiEBQQIhAAJAIAMNAEEAIAIgAkEARyAIQoCAwABWIAhCgIDAAFEbIgMbIQJCgIDAACAIIAMbIQgCQCAGQX9GDQAgBiACTSAJIAhYIAkgCFEbDQELIAUgAUHoB2xrQcCEPWwgAk0gCCABrSIJWiAIIAlRGyEACyAEQRBqJICAgIAAIAALnwEBAX8jgICAgABBEGsiBSSAgICAAAJAAkAgAyABfCIBIANUDQACQCAEIAJqIgRBgJTr3ANJDQAgAUJ/UQ0BIARBgOyUo3xqIQQgAUIBfCEBCyAFIAEgBBCugICAACAFKAIIIQQgBSkDACEBDAELQX8hBAsgAEH/k+vcAyAEIARBf0YiAhs2AgggAEJ/IAEgAhs3AwAgBUEQaiSAgICAAAu6BQEBfyOAgICAAEHgAWsiAySAgICAACADQQA2AMsBIANBADYCyAEgA0IANwPAASADQQA2ArgBIANCADcDsAEgA0EANgKoASADQgA3A6ABIANBfzYCmAEgA0EAOgB0IANBADYCcCADQX82AmggA0F/NgJYIANBfzYCSCADQX82AjggA0F/NgIoIANBADoAzwEgA0F/NgKAASADQX82AgggAyAAQQBHOgDMASADQX82AhggA0EAOgDNASADQQE6AMsBIANBAToAyQEgA0HQAWogA0IAEIOAgIAAAkACQAJAAkACQCADLQDJAUECRg0AIAMtAMsBRQ0BDAILIAMtAMsBIQACQCADLQDKAUEBRw0AIABBAXFFDQAgA0EANgK4ASADQgA3A7ABIANBADYCqAEgA0IANwOgASADQX82ApgBIANBAzoAyQEgA0F/NgIIDAILIABBAXENAQsgA0EAOgDKAQwBCwJAIAMtAMwBDQAgAygCCEF/Rw0AIANBADYCCCADQhk3AwALQQEhACADQQE6AM0BIAMtAMoBQQFHDQEgA0HQAWogA0EgakIZEISAgIAAQQQhACADKALYAUF/Rw0BIANBADoAygELIANBfzYCCCADQQA6AMsBQQYhAAsgAyAAOgDJAQJAAkACQAJAIAENACADQdABaiADEIWAgIAAIAMoAtgBQYSU69wDRg0BDAILIANB0AFqIANCGRCDgICAACADQdABaiADEIWAgIAAIAMoAtgBIQACQCACDQAgAEGElOvcA0cNAgwBCyADQdABaiADQhwQg4CAgAAgAEGElOvcA0YNACADKALYAUGElOvcA0cNAQtBASEAIAMtAMkBQQFGDQAgAygCCCIBQX9GDQFBAUECQQEgAykDAEIZURsgARshAAwBC0EAIQALIANB4AFqJICAgIAAIAALiAMCA38BfiOAgICAAEEQayIDJICAgIAAAkACQCABLQDLAUUNACABLQDJASIEQQZGDQAgASABLQDKASIFQQFzOgDKAQJAIAVBAUcNACABQQE6AMkBIAFBADYCGCABIAI3AxAgASABLQDNASAEQQRGciIEOgDNAQJAIARBAXENACAAQYKU69wDNgIIDAMLIABBg5Tr3AM2AggMAgsCQAJAIAEtAM0BDQACQCAEQQRHDQAgAEGAlOvcAzYCCAwECwJAIAEtAMwBQQFHDQAgAS0AzwFBAXFFDQAgASgCGCIEQX9GDQAgAyACQQAgASkDECAEEK+AgIAAIAMoAghBAEcgAykDACIGQgNWIAZCA1EbDQILIAFBAjoAyQEgAUEANgK4ASABQgA3A7ABIAFBADYCqAEgASACNwOgASABQX82ApgBIABBgZTr3AM2AggMAwsgBEEFRw0AIAFBADYCCCABQgA3AwALIAAgARCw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IQEgACgCCCIADQALC0EAQQAoAriJwIAAIgAgASAAIAFLG0F/IAAbNgKwicCAAA8LQQAgATYCmInAgABBAEEAKAKQicCAACAAaiIANgKQicCAACABIABBAXI2AgQgASAAaiAANgIADwsQkYCAgAAAC0EAIQECQEEAKAL4hsCAACIARQ0AQQAhAQNAIAFBAWohASAAKAIIIgANAAsLQQBBACgCuInAgAAiACABIAAgAUsbQX8gABs2ArCJwIAAIAQgAk0NAEEAQX82AqiJwIAADwsLVAACQCAAKAIAQX9GDQAgASgCACAAKAIEIAAoAgggASgCBCgCDBGAgICAAICAgIAADwsgASgCACABKAIEIAAoAgwoAgAiACgCACAAKAIEEI6AgIAAC/0BAgJ/AX4jgICAgABBIGsiAiSAgICAAAJAIAEoAgBBf0cNACABKAIMIQMgAkEANgIYIAJCgICAgBA3AhAgAkEQakHkgsCAACADKAIAIgMoAgAgAygCBBCOgICAABogAiACKAIYIgM2AgggAiACKQIQIgQ3AwAgASADNgIIIAEgBDcCAAsgASgCCCEDIAFBADYCCCABKQIAIQQgAUKAgICAEDcCACACIAM2AhggAiAENwMQAkBBDBCUgICAACIBDQBBBEEMEIiAgIAAAAsgASACKAIYNgIIIAEgAikDEDcCACAAQaCFwIAANgIEIAAgATYCACACQSBqJICAgIAAC6EBAgJ/AX4jgICAgABBIGsiAiSAgICAAAJAIAEoAgBBf0cNACABKAIMIQMgAkEANgIcIAJCgICAgBA3AhQgAkEUakHkgsCAACADKAIAIgMoAgAgAygCBBCOgICAABogAiACKAIcIgM2AhAgAiACKQIUIgQ3AwggASADNgIIIAEgBDcCAAsgAEGghcCAADYCBCAAIAE2AgAgAkEgaiSAgICAAAufAQEBfyOAgICAAEEQayIDJICAgIAAAkAgAiABaiIBIAJPDQBBAEEAEIeAgIAAAAsgA0EEaiAAKAIAIgIgACgCBCABIAJBAXQiAiABIAJLGyICQQggAkEISxsiAhCggICAAAJAIAMoAgRBAUcNACADKAIIIAMoAgwQh4CAgAAACyADKAIIIQEgACACNgIAIAAgATYCBCADQRBqJICAgIAAC4sHAQZ/AkACQCADQQBODQBBASEBQQQhAkEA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AhQgASACNgIYDwsPC0EAQQAoAoyJwIAAQX4gACgCHHdxNgKMicCAAAu0BAECfyAAIAFqIQICQAJAAkAgACgCBCIDQQFxDQAgA0ECcUUNASAAKAIAIgMgAWohAQJAIAAgA2siAEEAKAKYicCAAEcNACACKAIEQQNxQQNHDQFBACABNgKQicCAACACIAIoAgRBfnE2AgQgACABQQFyNgIEIAIgATYCAA8LIAAgAxCmgICAAAsCQAJAAkAgAigCBCIDQQJxDQAgAkEAKAKcicCAAEYNAiACQQAoApiJwIAARg0EIAIgA0F4cSIDEKaAgIAAIAAgAyABaiIBQQFyNgIEIAAgAWogATYCACAAQQAoApiJwIAARw0BQQAgATYCkInAgAAPCyACIANBfnE2AgQgACABQQFyNgIEIAAgAWogATYCAAsCQCABQYACSQ0AIAAgARCsgICAAA8LAkACQEEAKAKIicCAACICQQEgAUEDdnQiA3ENAEEAIAIgA3I2AoiJwIAAIAFB+AFxQYCHwIAAaiIBIQIMAQsgAUH4AXEiAUGAh8CAAGohAiABQYiHwIAAaigCACEBCyACIAA2AgggASAANgIMIAAgAjYCDCAAIAE2AggPC0EAIAA2ApyJwIAAQQBBACgClInAgAAgAWoiATYClInAgAAgACABQQFyNgIEIABBACgCmInAgABHDQBBAEEANgKQicCAAEEAQQA2ApiJwIAACw8LQQAgADYCmInAgABBAEEAKAKQicCAACABaiIBNgKQicCAACAAIAFBAXI2AgQgACABaiABNgIACyQAIAEoAgAgACgCACAAKAIEIAEoAgQoAgwRgICAgACAgICAAAtMAQJ/IAEoAgQhAiABKAIAIQMCQEEIEJSAgIAAIgENAEEEQQgQiICAgAAACyABIAI2AgQgASADNgIAIABBkIXAgAA2AgQgACABNgIACxQAIABBkIXAgAA2AgQgACABNgIACwwAIAAgASkCADcDAAvDAgEEf0EfIQICQCABQYCAgAhPDQAgAUEmIAFBCHZnIgJrdkEBcSACQQF0ckE+cyECCyAAQgA3AhAgACACNgIcIAJBAnRB8IXAgABqIQMCQEEAKAKMicCAAEEBIAJ0IgRxDQAgAyAANgIAIAAgAzYCGCAAIAA2AgwgACAANgIIQQBBACgCjInAgAAgBHI2AoyJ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',
      ),
      (c) => c.charCodeAt(0),
    )
    core = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
    $('#engine-note').textContent =
      'These simulations use XVP’s code to choose decoders, select a frame and recover from a lost connection.'
    $('#engine-note').dataset.engine = 'xvp'
  } catch {
    core = {
      select_decoder: (platform, own, ffmpeg) => (platform ? 0 : own ? 1 : ffmpeg ? 2 : 3),
      decide: (t, f, next, old) => (old || (next >= 0 && next <= t) ? 2 : f > t ? 0 : 1),
      recover: (live, pause, resume) => (pause && !resume ? 0 : live ? 1 : 2),
    }
    $('#engine-note').textContent =
      'XVP couldn’t start in this browser. The simulations use simplified playback rules.'
    $('#engine-note').dataset.engine = 'simulation'
  }
  const demo = $('#repair-clip'),
    play = $('#repair-play'),
    label = $('#repair-state')
  // The file has H.264 video and AC-3 sound. The browser of this example lacks AC-3, and
  // XVP has no H.264 decoder of its own.
  const decode = (track) =>
    core.select_decoder(
      Number(track === 'v' && $('#host-v').checked),
      Number(track === 'a' && $('#own-a').checked),
      +$('#ff-' + track).checked,
    )
  function select() {
    const video = decode('v'),
      audio = decode('a'),
      names = ['Browser', 'XVP', 'FFmpeg', 'None']
    $('#chosen-v').textContent = names[video]
    $('#chosen-a').textContent = names[audio]
    demo.pause()
    if (demo.readyState) demo.currentTime = 0
    demo.muted = audio === 3
    play.disabled = video === 3
    demo.style.visibility = video === 3 ? 'hidden' : 'visible'
    label.textContent = video === 3 ? 'No picture' : audio === 3 ? 'Silent' : 'Sound on'
    $('#repair-status').textContent =
      video === 3
        ? 'The preview needs a video decoder. Check Browser or FFmpeg in the Video column.'
        : audio === 3
          ? 'No audio decoder is available in this example. The preview is muted.'
          : video === audio
            ? 'XVP selected FFmpeg for both tracks. Enable Browser video to compare the selection.'
            : 'XVP selected ' +
              (video ? 'FFmpeg' : 'the browser') +
              ' for video and ' +
              (audio === 1 ? 'its own decoder' : 'FFmpeg') +
              ' for audio. Play the clip to hear the difference.'
    play.textContent = 'Play clip'
  }
  $('#repair table').onchange = select
  $('#repair-reset').onclick = () => {
    $('#host-v').checked = true
    $('#ff-v').checked = false
    $('#own-a').checked = false
    $('#ff-a').checked = false
    select()
  }
  play.onclick = () => {
    if (!demo.paused) {
      demo.pause()
      return
    }
    if (demo.ended) demo.currentTime = 0
    demo.play().catch((e) => {
      if (e.name !== 'AbortError')
        $('#repair-status').textContent =
          'The preview couldn’t play here. You can still change decoders and see XVP’s choices.'
    })
  }
  function updateLabel() {
    play.textContent = demo.ended
      ? 'Replay clip'
      : !demo.paused
        ? 'Pause'
        : demo.currentTime > 0
          ? 'Resume'
          : 'Play clip'
  }
  demo.onplay = demo.onpause = demo.onended = updateLabel
  select()

  const picks = Array.from(document.querySelectorAll('.pick')),
    next = $('#next-round'),
    verdict = $('#verdict')
  let round = 0,
    score = 0,
    done = false,
    entries,
    now,
    old,
    firstGame = true
  function initRound() {
    done = false
    const start = firstGame && round === 0 ? 24 : Math.floor(6 + Math.random() * 79)
    entries = [start, start + 1, start + 2]
    old = round === 2
    const offset =
      firstGame && round === 0
        ? 60
        : firstGame && round === 1
          ? 98
          : Math.floor(Math.random() * 3) * 42 + Math.floor(Math.random() * 26) + 4
    now = ms(start) + offset
    if (old) {
      entries = [start + 2, start + 1, start + 3]
      now = ms(start + 2) + 5 + (!firstGame && Math.random() < 0.5 ? 42 : 0)
    }
    $('#round-number').textContent = 'Example ' + (round + 1) + ' of 3'
    $('#round-score').textContent = 'Score ' + score + ' / 3'
    $('#queue-clock').textContent = stamp(now)
    $('#round-question').textContent = [
      'Compare the timestamps with the playback clock. Select the frame XVP should display.',
      'Compare the three timestamps with this clock reading. Which frame is due?',
      'The viewer just jumped to a different time. Which frame should XVP display now?',
    ][round]
    for (const [i, pick] of picks.entries()) {
      show(pick.querySelector('img'), entries[i])
      pick.querySelector('b').textContent = stamp(ms(entries[i]))
      pick.querySelector('span').textContent = old
        ? i === 0
          ? 'Before seek'
          : 'After seek'
        : 'Frame ' + (577 + entries[i])
      pick.classList.remove('best', 'guess')
      pick.removeAttribute('aria-disabled')
    }
    verdict.textContent =
      round === 2
        ? 'Ignore frames queued before the seek, even if their timestamps look right.'
        : 'Any frame with a timestamp later than the clock has to wait.'
    next.hidden = true
  }
  function judge(chosen) {
    if (done) return
    done = true
    const outcomes = entries.map((frame, i) =>
      core.decide(
        now,
        ms(frame),
        i < 2 && !(old && i === 0) ? ms(entries[i + 1]) : -1,
        Number(old && i === 0),
      ),
    )
    const winner = outcomes.indexOf(1),
      correct = chosen === winner
    if (correct) score++
    picks.forEach((p, i) => {
      p.setAttribute('aria-disabled', 'true')
      p.classList.toggle('best', winner === i)
      p.classList.toggle('guess', i === chosen && i !== winner)
      p.querySelector('span').textContent =
        old && i === 0 ? 'Before seek' : ['Wait', '✓ Show', 'Skip'][outcomes[i]]
    })
    const ahead = ms(entries[chosen]) - now
    const lead = correct
      ? 'Correct. '
      : old && chosen === 0
        ? 'That frame was queued before the seek. '
        : ahead > 0
          ? 'That frame is ' + ahead + ' ms early. '
          : 'A newer frame is already due. '
    const reason = old
      ? winner === 1
        ? 'The last frame is still early.'
        : 'Both new frames are due. XVP uses the later one.'
      : [
          'The other two frames are still early.',
          'The middle frame is the latest one due.',
          'All three frames are due. The last one is the most recent.',
        ][winner]
    verdict.textContent = lead + 'XVP displays ' + stamp(ms(entries[winner])) + '. ' + reason
    $('#round-score').textContent = 'Score ' + score + ' / 3'
    next.hidden = false
    next.textContent = round === 2 ? 'Try new times' : 'Next example'
  }
  picks.forEach((b, i) => (b.onclick = () => judge(i)))
  next.onclick = () => {
    if (round === 2) {
      round = 0
      score = 0
      firstGame = false
    } else round++
    initRound()
    picks[0].focus({ preventScroll: true })
  }
  initRound()

  const wire = $('#wire'),
    intent = $('#intent-button'),
    liveBtn = $('#channel'),
    fileBtn = $('#recording')
  let live = true,
    stage = 0,
    paused = false
  function setStage(value, resume = false) {
    stage = value
    const offline = stage === 1
    let outcome = -1,
      msg
    if (!stage)
      msg =
        'The ' +
        (live ? 'live channel' : 'recording') +
        ' is at 25 s. Cut the signal to simulate a three-second interruption.'
    else if (offline)
      msg = paused
        ? 'Pause cancels automatic playback. Restore the signal to see the result.'
        : 'Playback stopped at 25 s. Choose Pause to prevent an automatic restart, or restore the signal to resume.'
    else {
      outcome = core.recover(+live, +paused, +resume)
      msg = [
        'Still paused at 25 s. Press Play to ' +
          (live ? 'join the live broadcast at 28 s.' : 'resume the recording at 25 s.'),
        'The live broadcast continued for three seconds. XVP rejoins it at 28 s.',
        'XVP resumes the recording at 25 s, where playback stopped.',
      ][outcome]
    }
    show($('#outage-picture'), outcome === 1 ? 96 : 24)
    $('#outage-state').textContent =
      (offline
        ? 'Signal lost'
        : outcome === 0
          ? 'Paused'
          : outcome === 1
            ? 'Live'
            : live
              ? 'Live'
              : 'Recording') +
      ' · ' +
      (outcome === 1 ? '28' : '25') +
      ' s'
    $('#outage').classList.toggle('disconnected', offline)
    $('#signal').textContent = offline ? 'Lost' : 'Available'
    $('#intent').textContent = paused && !resume ? 'Pause' : 'Play'
    $('#response').textContent = msg
    wire.textContent = stage === 0 ? 'Cut signal' : offline ? 'Restore signal' : 'Reset'
    intent.hidden = !((offline && !paused) || outcome === 0)
    intent.textContent = offline ? 'Pause' : 'Play'
    wire.classList.toggle('primary', outcome !== 0)
    intent.classList.toggle('primary', outcome === 0)
  }
  function chooseSource(isLive) {
    live = isLive
    paused = false
    liveBtn.setAttribute('aria-pressed', String(live))
    fileBtn.setAttribute('aria-pressed', String(!live))
    setStage(0)
  }
  liveBtn.onclick = () => {
    if (!live) chooseSource(true)
  }
  fileBtn.onclick = () => {
    if (live) chooseSource(false)
  }
  wire.onclick = () => {
    if (stage === 2) chooseSource(live)
    else setStage(stage + 1)
  }
  intent.onclick = () => {
    if (stage === 1) {
      paused = true
      setStage(1)
    } else setStage(2, true)
    wire.focus({ preventScroll: true })
  }
  chooseSource(true)
  const speed = $('#speed'),
    start = $('#simulate'),
    reset = $('#reset-buffer'),
    reserve = $('#reserve'),
    prediction = $('#prediction')
  let amount = 6,
    running = false,
    waiting = false,
    prev = 0,
    raf = 0,
    played = 0
  for (let i = 0; i < 12; i++) reserve.append(document.createElement('span'))
  function paint() {
    const rate = speed.valueAsNumber,
      flow = rate / 5
    if (speed.dataset.last !== speed.value) {
      speed.dataset.last = speed.value
      $('#mbps').textContent = rate + ' Mbps'
      speed.setAttribute('aria-valuetext', rate + ' megabits per second')
    }
    $('#seconds').textContent = amount.toFixed(1) + ' s buffered'
    show($('#stream-picture'), Math.floor(played * 24) % 96)
    const state = !running ? (played === 0 ? 'Ready' : 'Paused') : waiting ? 'Buffering' : 'Playing'
    $('#stream-state').textContent = state + ' · ' + played.toFixed(1) + ' s'
    for (let i = 0; i < 12; i++)
      reserve.children[i].style.setProperty(
        '--full',
        Math.max(0, Math.min(1, amount - i)) * 100 + '%',
      )
    let msg
    if (!running)
      msg =
        played === 0
          ? flow < 1
            ? 'At this speed, the buffer will empty in ' +
              Number((6 / (1 - flow)).toFixed(1)) +
              ' seconds.'
            : flow === 1
              ? 'At 5 Mbps the buffer will stay at six seconds.'
              : 'At this speed, the buffer will fill while the clip plays.'
          : 'Simulation paused. Change the connection speed or resume playback.'
    else if (waiting)
      msg =
        rate === 0
          ? 'The buffer is empty. Increase the connection speed to download more video.'
          : 'Refilling the buffer. Playback will resume when two seconds are ready.'
    else if (flow === 0)
      msg = 'No new data is arriving. Each second of playback uses one green block.'
    else if (flow < 1)
      msg =
        'The video needs 5 Mbps. At ' +
        rate +
        ' Mbps the buffer shrinks by ' +
        Number((1 - flow).toFixed(1)) +
        ' s each second.'
    else if (flow === 1)
      msg = 'The buffer stays level. Each second of playback uses one second of downloaded video.'
    else if (amount >= 12)
      msg = 'The buffer is full. The player can slow its downloads and keep playing.'
    else
      msg =
        'At ' +
        rate +
        ' Mbps the buffer grows by ' +
        Number((flow - 1).toFixed(1)) +
        ' s each second during playback.'
    if (prediction.textContent !== msg) prediction.textContent = msg
  }
  function tick(t) {
    if (!running) return
    const dt = Math.max(0, Math.min((t - prev) / 1000, 0.25))
    prev = t
    const available = amount + (dt * speed.valueAsNumber) / 5
    const watched = waiting ? 0 : Math.min(dt, available)
    played += watched
    amount = Math.min(12, available - watched)
    if (!waiting && amount <= 0) waiting = true
    else if (waiting && amount >= 2) waiting = false
    paint()
    raf = requestAnimationFrame(tick)
  }
  function stop() {
    running = false
    cancelAnimationFrame(raf)
    start.textContent = 'Resume'
    paint()
  }
  start.onclick = () => {
    if (running) stop()
    else {
      running = true
      prev = performance.now()
      start.textContent = 'Pause'
      raf = requestAnimationFrame(tick)
    }
  }
  speed.oninput = paint
  reset.onclick = () => {
    stop()
    waiting = false
    amount = 6
    played = 0
    speed.value = 0
    start.textContent = 'Run simulation'
    paint()
  }
  document.addEventListener('visibilitychange', () => {
    if (document.hidden && running) stop()
  })
  new IntersectionObserver((items) => {
    if (running && !items[0].isIntersecting) stop()
  }).observe($('.buffer'))
  paint()

  ;(() => {
    const tour = $('#frame-tour'),
      data = {
        start: 20989738,
        packets: [
          [20989738, 103242, 30000000, true],
          [21095037, 51937, 30166667, false],
          [21149043, 13064, 30083333, false],
          [21164147, 6411, 30041667, false],
          [21172605, 6354, 30125000, false],
          [21181033, 35604, 30250000, false],
          [21218624, 5465, 30208333, false],
          [21226181, 37221, 30416667, false],
          [21264432, 11732, 30333333, false],
          [21278196, 4986, 30291667, false],
          [21285219, 4974, 30375000, false],
          [21292266, 36485, 30583333, false],
          [21330782, 9982, 30500000, false],
          [21342797, 5608, 30458333, false],
          [21350447, 4514, 30541667, false],
          [21356973, 29236, 30750000, false],
          [21388284, 8673, 30666667, false],
          [21399016, 4668, 30625000, false],
          [21405750, 4372, 30708333, false],
          [21412155, 20659, 30916667, false],
          [21434877, 10076, 30833333, false],
          [21447029, 4602, 30791667, false],
          [21453640, 5340, 30875000, false],
          [21461055, 129772, 31083333, false],
          [21592827, 25502, 31000000, false],
          [21620390, 5555, 30958333, false],
          [21628027, 12141, 31041667, false],
          [21642219, 46097, 31250000, false],
          [21690365, 25400, 31166667, false],
          [21716798, 12330, 31125000, false],
          [21731177, 12270, 31208333, false],
          [21745476, 44514, 31416667, false],
          [21792046, 24400, 31333333, false],
          [21818495, 12148, 31291667, false],
          [21832647, 11503, 31375000, false],
          [21846206, 67401, 31583333, false],
          [21915681, 26627, 31500000, false],
          [21944384, 12215, 31458333, false],
          [21958972, 11975, 31541667, false],
          [21973323, 50975, 31750000, false],
          [22026346, 25071, 31666667, false],
          [22053462, 11820, 31625000, false],
          [22067320, 11820, 31708333, false],
          [22081179, 50227, 31916667, false],
          [22133488, 24290, 31833333, false],
          [22159793, 11751, 31791667, false],
          [22173593, 11484, 31875000, false],
          [22187109, 15009, 31958333, false],
        ],
        extra: 'AWQAKP/hAB1nZAAorNlAeAIn5ZqAgICgAAADACAAAAYB4wYywAEABWjr5yyL/fj4AA==',
        pictures: {
          721: 'frames/scene-118.jpg',
          754: 'frames/scene-119.jpg',
          755: 'frames/scene-120.jpg',
          756: 'frames/scene-121.jpg',
          757: 'frames/scene-14.jpg',
          758: 'frames/scene-122.jpg',
        },
        peaks: [
          120, 102, 75, 83, 73, 81, 89, 113, 78, 98, 113, 79, 90, 86, 68, 93, 105, 70, 90, 117, 102,
          61, 74, 87, 66, 74, 71, 100, 56, 88, 75, 75, 62, 88, 58, 108, 99, 103, 118, 116, 79, 48,
          109, 86, 78, 64, 83, 64, 108, 89, 88, 67, 77, 80, 75, 102, 106, 73, 75, 105, 11679, 11395,
          11244, 12422, 12027, 9372, 5442, 6716, 9428, 10747, 10903, 10184, 10433, 9922, 11592,
          11149, 10739, 9536, 9505, 9321, 8406, 8341, 7992, 8141, 7947, 8156, 8441, 8243, 7624,
          6588, 6253, 5755, 5320, 4758, 4576, 4469, 5239, 6303, 7426, 8015, 7716, 6274, 3638, 7921,
          8774, 7129, 6029, 7321, 6938, 4287, 7355, 7609, 6938, 7524, 7298, 6198, 4092, 2960, 4696,
          4663, 3484, 2769, 4112, 5015, 5600, 5713, 4853, 5323, 6157, 6220, 5782, 5759, 6734, 6729,
          6245, 4195, 3592, 2874, 3093, 3814, 3560, 4181, 4656, 4497, 3617, 3140, 3103, 2756, 3256,
          4054,
        ],
        audio: 'clips/bell.wav',
        edges: [
          [0, 0, 103, 255, 65, 158, 100, 69],
          [74, 56, 244, 7, 71, 234, 61, 128],
        ],
      },
      run = {
        events: [
          {
            name: 'play',
            at: 0,
          },
          {
            name: 'opened',
            at: 49,
          },
          {
            name: 'toggle',
            at: 49.6,
          },
          {
            name: 'read',
            at: 111,
            a: 19870933,
            b: 20133077,
          },
          {
            name: 'read',
            at: 112.7,
            a: 20133077,
            b: 20395221,
          },
          {
            name: 'sound',
            at: 679.2,
            frame: 31487999,
            samples: 1024,
          },
          {
            name: 'schedule',
            at: 1345.6,
            frame: 31487999,
            when: 1.6053323329999976,
            trim: 0,
            clock: 1.2693333333333334,
          },
          {
            name: 'demux',
            at: 1346.1,
            frame: 31500000,
            bytes: 68020,
          },
          {
            name: 'decode',
            at: 1346.4,
            frame: 31500000,
            type: 'delta',
            bytes: 68020,
          },
          {
            name: 'decode',
            at: 1346.5,
            frame: 31416667,
            type: 'delta',
            bytes: 32937,
          },
          {
            name: 'decode',
            at: 1346.5,
            frame: 31375000,
            type: 'delta',
            bytes: 22632,
          },
          {
            name: 'decode',
            at: 1346.7,
            frame: 31458333,
            type: 'delta',
            bytes: 22443,
          },
          {
            name: 'decode',
            at: 1347,
            frame: 31541667,
            type: 'delta',
            bytes: 21521,
          },
          {
            name: 'queue',
            at: 1350,
            frame: 31375000,
            w: 1920,
            h: 1080,
            format: 'NV12',
          },
          {
            name: 'queue',
            at: 1350,
            frame: 31416667,
            w: 1920,
            h: 1080,
            format: 'NV12',
          },
          {
            name: 'queue',
            at: 1350.3,
            frame: 31458333,
            w: 1920,
            h: 1080,
            format: 'NV12',
          },
          {
            name: 'queue',
            at: 1350.4,
            frame: 31500000,
            w: 1920,
            h: 1080,
            format: 'NV12',
          },
          {
            name: 'queue',
            at: 1351.8,
            frame: 31541667,
            w: 1920,
            h: 1080,
            format: 'NV12',
          },
          {
            name: 'draw',
            at: 1728.6,
            frame: 31375000,
            clock: 1.6533333333333333,
          },
          {
            name: 'draw',
            at: 1761.9,
            frame: 31416667,
            clock: 1.6853333333333333,
          },
          {
            name: 'draw',
            at: 1811.9,
            frame: 31458333,
            clock: 1.7333333333333334,
          },
          {
            name: 'draw',
            at: 1845.5,
            frame: 31500000,
            clock: 1.7706666666666666,
          },
          {
            name: 'canvas',
            at: 1845.5,
            frame: 31500000,
          },
          {
            name: 'close',
            at: 1845.7,
            frame: 31500000,
          },
          {
            name: 'draw',
            at: 1895.2,
            frame: 31541667,
            clock: 1.8186666666666667,
          },
        ],
        media: {
          decoder: 'avc1.640028',
          audio: 'mp4a.40.2',
          fps: 24,
          origin: 0,
        },
      }
    function paintFrame(ctx, frame, geometry, maxSize) {
      const { canvas } = ctx
      const width = geometry?.width ?? frame.displayWidth
      const height = geometry?.height ?? frame.displayHeight
      const scale = maxSize ? Math.min(1, maxSize / Math.max(width, height)) : 1
      const w = Math.max(1, Math.round(width * scale))
      const h = Math.max(1, Math.round(height * scale))
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w
        canvas.height = h
      }
      if (scale === 1 && !geometry) return ctx.drawImage(frame, 0, 0)
      ctx.setTransform(w / width, 0, 0, h / height, 0, 0)
      try {
        if (geometry) {
          const { a, b, c, d, e, f } = geometry.transform
          ctx.transform(a, b, c, d, e, f)
          ctx.drawImage(frame, 0, 0, geometry.drawWidth, geometry.drawHeight)
        } else ctx.drawImage(frame, 0, 0)
      } finally {
        ctx.resetTransform()
      }
    }

    const get = (name) =>
      run.events.find(
        (item) =>
          item.name === name &&
          (!item.frame || item.frame === 31500000 || name === 'sound' || name === 'schedule'),
      )
    const time = (name) => get(name).at
    const pictureNum = (n) => Math.round((n * 24) / 1000000) + 1
    const packet = data.packets.find((i) => i[2] === 31500000)
    const number = (n) => n.toLocaleString('en-US')
    const bytesOf = (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0))
    const size = packet[1],
      cut = Math.floor(size / 2)
    const elapsed = (t) => number(t) + ' ms'
    const soundLead = Math.round((get('schedule').when - get('schedule').clock) * 1000)
    const scenes = [...tour.querySelectorAll('.ft-scene')],
      tabs = [...tour.querySelectorAll('[data-layer]')]
    const controls = tour.querySelector('.ft-control'),
      back = $('#ft-prev'),
      nextStep = $('#ft-next'),
      go = $('#ft-run'),
      more = $('#ft-tech')
    const poster = $('#ft-begin'),
      clock = $('#ft-slider'),
      chooser = $('#ft-decision')
    const realRust = $('#engine-note').dataset.engine === 'xvp'
    const fallback =
      'This browser is using a still of the same frame extracted with FFmpeg. The recording and the timing controls still work.'
    const introRuntime =
      'Select Decode to see whether your browser can decode the original H.264 video here.'
    $('#ft-runtime').textContent = introRuntime
    $('#ft-rust').textContent =
      (realRust
        ? 'The Clock step runs XVP’s timing code locally using WebAssembly.'
        : 'The Clock step uses a JavaScript version of XVP’s timing rule in this browser.') +
      ' The slider uses whole milliseconds and only shows frames that are due. During playback XVP can also account for the display’s refresh rate and the delay before sound reaches the speakers.'
    const root = 'packages/xvp-web/src/'
    const info = [
      [
        'Web player',
        'Open the file and start at 30 seconds',
        'XVP opened the MP4, checked which decoders Chrome supported and started playback at 30 seconds.',
        'The test app calls open, seek and toggle in sequence. Opening the file can prepare a preview. The play request tells XVP to keep advancing. In this run the browser supported H.264 video and AAC audio.',
        root + 'player.ts · Player.open → Player.seek → Player.toggle',
        'toggle',
      ],
      [
        'File reader',
        'Read the bytes for frame 757',
        'A packet can cross a block boundary. The green strip shows what happens if a read ends halfway through frame 757’s packet.',
        'XVP asks the browser for one block at a time, so the page stays responsive. Each block contains 262,144 bytes (256 KiB). The packet begins at byte offset ' +
          number(packet[0]) +
          '. In this example the first read supplies ' +
          number(cut) +
          ' bytes of the packet and the next supplies ' +
          number(size - cut) +
          '.',
        root + 'file.ts · LocalBytes.read → Blob.slice',
        'read',
      ],
      [
        'Audio track',
        'Schedule the sound in parallel',
        'XVP separates the audio packets and Chrome decodes them. XVP schedules the bell while frame 757 is still compressed.',
        'XVP scheduled this block of audio about ' +
          soundLead +
          ' ms in advance using Web Audio. The block starts at 31.488 seconds and contains 1,024 samples per channel. The 31.500-second marker falls 12 ms into it, or 576 samples at 48,000 samples per second.',
        root + 'segment.ts · decodeAudio → OutputQueue.sound → Player.schedule',
        'schedule',
      ],
      [
        'Video demuxer',
        'Separate the video packet',
        'XVP’s MP4 reader finds the video packet (V) among the audio packets (A). It returns the compressed frame and its presentation timestamp, 31.500 seconds.',
        'Boxes show packets in file order, with widths drawn for illustration. Two hexadecimal digits represent one byte. XVP wraps the data in an EncodedVideoChunk. The packet’s decoding timestamp is 31.417 seconds and its presentation timestamp is 31.500 seconds.',
        'crates/xvp-core/src/file.rs · File::next → ' + root + 'file.ts · packets',
        'demux',
      ],
      [
        'Video decoder',
        'Reconstruct the picture',
        'Chrome starts at keyframe 721, 30 seconds into the video. It rebuilds frame 757 from earlier frames and can use a later one, frame 759.',
        'Frame 757 is an H.264 B-frame. XVP submits it as a delta chunk, which depends on earlier decoding work. The browser can accept several packets before it returns a VideoFrame. In this run the result was a 1,920 × 1,080 picture in the NV12 pixel format.',
        root + 'decode.ts · feed → VideoDecoder.decode → Segment.picture',
        'decode',
      ],
      [
        'Frame queue',
        'Compare decoding and display order',
        'Select Decoder input. Among these four pictures, frame 755 arrives before 754 and frame 757 before 756. Switch to Display order to see how XVP queues the pictures by timestamp.',
        'Frame 755 is a P-frame. The other three are B-frames. The decoder also receives frame 759 before 757, so it can use a later picture as a reference. The decoder returns these four pictures in display order. XVP adds a reference to each VideoFrame and its timestamp to the queue. Seeking clears the old queue.',
        root + 'segment.ts · Segment.picture → OutputQueue.picture',
        'queue',
      ],
      [
        'Playback clock',
        'Choose a frame by its timestamp',
        'Move the clock to simulate an earlier or later screen refresh. XVP picks the latest frame due at that time. Select Draw to see it.',
        'During playback, XVP uses the audio clock to estimate the current time in the video. It can account for display timing and audio output delay. This example rounds timestamps to milliseconds and allows no early display.',
        'crates/xvp-core/src/output.rs · Presentation.refresh → Playback.frame → Timeline.frame',
        'draw',
      ],
      [
        'Browser display',
        'Draw frame 757 on screen',
        'XVP draws the frame on a canvas. The browser can show it on the next refresh. Select Play clip to watch the 1.5 seconds leading up to frame 757.',
        'XVP draws at most one frame per refresh. A second draw would replace the first before you saw it. After drawing, XVP closes the VideoFrame so the decoder can reuse its resources.',
        root + 'player.ts · Player.draw → display.ts · paintFrame → drawImage → VideoFrame.close',
        'canvas',
      ],
    ]
    const details = {
      play: 'Play clicked',
      opened: 'File inspected and decoders chosen',
      toggle: 'XVP receives the request to play from 30 s',
      read: 'First read containing part of frame 757',
      sound: 'Bell audio block enters the queue',
      schedule: 'XVP schedules the audio block in Web Audio',
      demux: 'FFmpeg supplies the video packet',
      decode: 'Packet submitted to the video decoder',
      queue: 'Frame 757 enters the queue',
      canvas: 'Canvas receives frame 757',
      close: 'XVP releases the frame',
    }
    let reads = 0
    for (const entry of run.events) {
      if (
        !(entry.name in details) ||
        (entry.frame && entry.frame !== 31500000 && !['sound', 'schedule'].includes(entry.name))
      )
        continue
      const li = document.createElement('li'),
        date = document.createElement('b'),
        event = document.createElement('span')
      date.textContent = elapsed(entry.at)
      event.textContent =
        entry.name === 'read' && ++reads === 2
          ? 'Next read covers the rest of the packet'
          : details[entry.name]
      li.classList.toggle('ft-event-a', ['sound', 'schedule'].includes(entry.name))
      li.append(date, event)
      $('.ft-events').append(li)
    }
    $('#ft-duration').textContent =
      'Frame 757 entered the queue about ' +
      (time('queue') - time('decode')).toFixed(1) +
      ' ms after XVP submitted its packet. It waited another ' +
      Math.round(time('canvas') - time('queue')) +
      ' ms before XVP drew it.'
    // Keep the entire walkthrough operable on first focus, but defer the large stills.
    const neighbor = new Image()
    function loadPictures() {
      if (neighbor.hasAttribute('src')) return
      for (const img of tour.querySelectorAll('[data-still]'))
        img.src = data.pictures[img.dataset.still]
      neighbor.src = data.pictures[758]
    }
    whenNear('#frame-tour', loadPictures)
    const samplePic = (n) =>
      n === 758 ? neighbor : tour.querySelector('img[data-still="' + n + '"]')
    const decoded = $('#ft-decoded'),
      out = $('#ft-output')
    let decodeJob,
      method = 'pending',
      position = -1,
      moving = false,
      handle = 0,
      selected = 757,
      tail = false
    function showRaw() {
      $('#ft-hex').textContent = data.edges[tail ? 1 : 0]
        .map((b) => b.toString(16).padStart(2, '0').toUpperCase())
        .join(' ')
      $('#ft-which').textContent = tail ? 'Last 8 bytes' : 'First 8 bytes'
      $('#ft-bytes').textContent = tail ? 'Show first 8 bytes' : 'Show last 8 bytes'
    }
    showRaw()
    $('#ft-bytes').onclick = () => {
      pauseTour()
      tail = !tail
      showRaw()
    }
    function renderPicture(canvas, source) {
      const c = canvas.getContext('2d', { alpha: false })
      canvas.width = source.naturalWidth || source.width
      canvas.height = source.naturalHeight || source.height
      c.drawImage(source, 0, 0)
    }
    neighbor.onload = () => {
      if (position === 7 && selected === 758) showResult()
    }
    function showResult() {
      const src = selected === 757 ? decoded : samplePic(selected)
      if (selected !== 757 && !src.naturalWidth) return
      renderPicture(out, src)
      const text = 'Frame ' + selected + ' · ' + ((selected - 1) / 24).toFixed(3) + ' s'
      $('#ft-output-label').textContent = text
      out.setAttribute('aria-label', text + ' on the canvas')
      $('#ft-zoom-title').textContent = text
    }
    async function rebuild() {
      const reference = samplePic(757)
      if (!reference.naturalWidth) await reference.decode()
      renderPicture(decoded, reference)
      $('#ft-mode').textContent = 'Rebuilding the picture…'
      let decoder,
        timed,
        found = false
      try {
        if (!window.VideoDecoder || !window.EncodedVideoChunk) throw Error('Missing WebCodecs')
        const config = {
          codec: run.media.decoder,
          codedWidth: 1920,
          codedHeight: 1080,
          description: bytesOf(data.extra),
        }
        const check = await VideoDecoder.isConfigSupported(config)
        if (!check.supported) throw Error('Unsupported codec')
        const response = await fetch('frames/packets.bin')
        if (!response.ok) throw Error('Packets unavailable')
        const bits = new Uint8Array(await response.arrayBuffer())
        const failed = new Promise((_, reject) => {
          timed = setTimeout(() => reject(Error('Decoder timeout')), 6000)
          decoder = new VideoDecoder({
            error: reject,
            output: (frame) => {
              try {
                if (frame.timestamp === 31500000) {
                  paintFrame(decoded.getContext('2d', { alpha: false }), frame)
                  found = true
                }
              } catch (e) {
                reject(e)
              } finally {
                frame.close()
              }
            },
          })
        })
        decoder.configure(config)
        for (const [pos, count, ts, key] of data.packets) {
          const encoded = new EncodedVideoChunk({
            type: key ? 'key' : 'delta',
            timestamp: ts,
            data: bits.subarray(pos - data.start, pos - data.start + count),
          })
          decoder.decode(encoded)
        }
        await Promise.race([decoder.flush(), failed])
        if (!found) throw Error('Missing output frame')
        method = 'webcodecs'
        $('#ft-mode').textContent = 'Decoded here · 1,920 × 1,080'
        $('#ft-runtime').textContent =
          'Your browser decoded the sample’s H.264 packets with WebCodecs. XVP’s paintFrame function drew the frame. The neighboring frames are still images.'
      } catch {
        method = 'still'
        $('#ft-mode').textContent = 'Still from the original · FFmpeg'
        $('#ft-runtime').textContent = fallback
      } finally {
        clearTimeout(timed)
        if (decoder && decoder.state !== 'closed') decoder.close()
        tour.dataset.decoder = method
        if (position === 7) showResult()
      }
    }
    const hear = $('#ft-hear'),
      playSound = new Audio()
    playSound.preload = 'none'
    playSound.src = data.audio
    const peak = Math.max(...data.peaks)
    $('#ft-waveform path').setAttribute(
      'd',
      data.peaks
        .map((v, i) => 'M' + (3 * i + 1.5) + ' ' + (45 - (43 * v) / peak) + ' v' + (86 * v) / peak)
        .join(' '),
    )
    let soundTick
    function updateSound() {
      $('#ft-audiohead').style.left = (playSound.currentTime / 1.25) * 100 + '%'
      if (!playSound.paused) soundTick = requestAnimationFrame(updateSound)
    }
    hear.onclick = () => {
      pauseTour()
      for (const v of document.querySelectorAll('video')) v.pause()
      playSound.currentTime = 0
      playSound.play().catch(() => {
        if (position === 2) hear.textContent = 'Audio unavailable'
      })
    }
    playSound.onplay = () => {
      cancelAnimationFrame(soundTick)
      $('#ft-audiohead').hidden = false
      updateSound()
    }
    playSound.onpause = () => {
      cancelAnimationFrame(soundTick)
      $('#ft-audiohead').hidden = true
    }
    const strip = $('#ft-filmstrip'),
      columns = [...strip.children]
    function order(inputOrder) {
      const lefts = columns.map((im) => im.getBoundingClientRect().left)
      const seq = data.packets.map((one) => pictureNum(one[2])).filter((n) => n >= 754 && n <= 757)
      if (!inputOrder) seq.sort((a, b) => a - b)
      strip.replaceChildren(...seq.map((n) => columns[n - 754]))
      if (!reduced.matches && position === 5)
        columns.forEach((card, i) => {
          const dx = lefts[i] - card.getBoundingClientRect().left
          if (dx)
            card.animate?.(
              [{ transform: 'translateX(' + dx + 'px)' }, { transform: 'translateX(0)' }],
              { duration: 480, easing: 'ease-in-out' },
            )
        })
      $('#ft-order-a').setAttribute('aria-pressed', String(inputOrder))
      $('#ft-order-b').setAttribute('aria-pressed', String(!inputOrder))
      strip.setAttribute(
        'aria-label',
        (inputOrder ? 'Decoder input' : 'Display order') + ' · ' + seq.join(', '),
      )
    }
    $('#ft-order-a').onclick = () => {
      pauseTour()
      order(true)
    }
    $('#ft-order-b').onclick = () => {
      pauseTour()
      order(false)
    }
    function judgeTime() {
      const ticks = clock.valueAsNumber,
        rule = core.decide(ticks, 31500, 31542, 0)
      selected = 756 + rule
      const text = stamp(ticks)
      clock.setAttribute('aria-valuetext', text)
      $('#ft-clocktime').textContent = text
      chooser.textContent = ['Keep 756 · Wait for 757', 'Show 757', 'Skip 757 · Show 758'][rule]
      ;[...tour.querySelectorAll('.ft-due span')].forEach((span, i) =>
        span.classList.toggle('ft-chosen', i === rule),
      )
    }
    clock.oninput = () => {
      pauseTour()
      judgeTime()
    }
    $('#ft-resetclock').onclick = () => {
      pauseTour()
      clock.value = 31500
      judgeTime()
    }
    // The short clip supplies the sound and lead-in frames. Freeze on our own
    // decoded frame at the flash and let the bell ring out.
    const realTime = $('#ft-real'),
      expand = $('#ft-expand')
    const leadIn = document.createElement('video')
    leadIn.playsInline = true
    leadIn.preload = 'none'
    let leadTick = 0,
      liveRun = 0,
      playingLead = false
    function endLead() {
      if (!playingLead) return
      liveRun++
      playingLead = false
      leadIn.pause()
      cancelAnimationFrame(leadTick)
      realTime.textContent = 'Play clip'
      expand.hidden = false
      if (position === 7) showResult()
    }
    realTime.onclick = async () => {
      if (playingLead) {
        endLead()
        return
      }
      const id = ++liveRun
      for (const v of document.querySelectorAll('video')) v.pause()
      if (!leadIn.src) leadIn.src = $('#repair-clip').getAttribute('src')
      leadIn.currentTime = 0
      playingLead = true
      expand.hidden = true
      realTime.textContent = 'Stop'
      let previous = -1
      try {
        await leadIn.play()
      } catch {
        if (id === liveRun) {
          endLead()
          $('#ft-description').textContent =
            'The moving preview is unavailable in this browser. You can still inspect the frame or adjust the clock.'
        }
        return
      }
      function render() {
        if (id !== liveRun || !playingLead) return
        const t = leadIn.currentTime
        const index = Math.min(36, Math.floor(t * 24))
        if (t >= 2.38 || leadIn.ended) {
          endLead()
          return
        }
        if (index === 36) {
          if (previous < 36) {
            showResult()
            previous = 36
          }
        } else if (previous !== index && leadIn.readyState >= 2) {
          if (out.width !== leadIn.videoWidth) {
            out.width = leadIn.videoWidth
            out.height = leadIn.videoHeight
          }
          out.getContext('2d', { alpha: false }).drawImage(leadIn, 0, 0)
          $('#ft-output-label').textContent =
            'Frame ' + (721 + index) + ' · ' + (30 + index / 24).toFixed(3) + ' s'
          previous = index
        }
        leadTick = requestAnimationFrame(render)
      }
      render()
    }
    document.addEventListener(
      'play',
      (ev) => {
        if (ev.target !== leadIn && ev.target instanceof HTMLMediaElement) endLead()
      },
      true,
    )

    function renderStep(to) {
      loadPictures()
      endLead()
      position = to
      tour.dataset.step = position
      const active = info[position]
      scenes.forEach((panel, index) => (panel.hidden = index !== position + 1))
      tabs.forEach((tab, i) => {
        if (i === position) tab.setAttribute('aria-current', 'step')
        else tab.removeAttribute('aria-current')
        tab.classList.toggle('passed', i < position)
      })
      more.open = false
      more.hidden = controls.hidden = false
      if (position !== 2) playSound.pause()
      if (position >= 4) decodeJob ??= rebuild()
      const altered = position === 7 && selected !== 757
      $('#ft-part').textContent = active[0]
      const simulation = position === 6 || (position === 7 && clock.valueAsNumber !== 31500)
      $('#ft-elapsed').textContent = simulation
        ? 'Simulated clock'
        : elapsed(time(active[5])) + ' after Play'
      $('#ft-title').textContent = altered ? 'Display frame ' + selected : active[1]
      $('#ft-description').textContent = altered
        ? (selected === 756
            ? 'At ' +
              stamp(clock.valueAsNumber) +
              ', frame 757 is still early. Frame 756 stays on screen until the clock reaches 31.500 s.'
            : 'At ' +
              stamp(clock.valueAsNumber) +
              ', frame 758 is already due. XVP skips 757 to keep the picture in sync with the sound.') +
          ' To return to frame 757, select Clock, Reset clock and Draw.'
        : active[2]
      $('#ft-note').textContent = active[3]
      $('#ft-code').textContent = active[4]
      if (position === 5 && moving && !reduced.matches) {
        order(true)
        setTimeout(() => {
          if (position === 5 && moving) order(false)
        }, 2200)
      }
      if (position === 6) judgeTime()
      if (position === 7) showResult()
      if (
        (position === 7 && document.activeElement === go) ||
        (position === 0 && document.activeElement === back)
      )
        nextStep.focus({ preventScroll: true })
      back.disabled = position === 0
      go.hidden = position === 7
      realTime.hidden = position !== 7 || altered
      nextStep.classList.toggle('primary', position !== 7 || altered)
      nextStep.textContent = position === 7 ? 'Restart' : 'Next →'
    }
    function pauseTour() {
      moving = false
      clearTimeout(handle)
      go.textContent = 'Auto-advance'
      go.removeAttribute('aria-pressed')
    }
    function advance() {
      if (!moving) return
      if (position === 7) {
        pauseTour()
        return
      }
      go.textContent = 'Pause steps'
      go.setAttribute('aria-pressed', 'true')
      handle = setTimeout(() => {
        renderStep(position + 1)
        advance()
      }, 9000)
    }
    function manual(i) {
      pauseTour()
      renderStep(i)
    }
    function begin() {
      manual(0)
      clock.value = 31500
      judgeTime()
      order(false)
      tail = false
      showRaw()
      nextStep.focus({ preventScroll: true })
      if (controls.getBoundingClientRect().bottom > innerHeight)
        controls.scrollIntoView({ block: 'nearest' })
    }
    tabs.forEach((b, i) => (b.onclick = () => manual(i)))
    poster.onclick = begin
    back.onclick = () => {
      manual(Math.max(0, position - 1))
      if (!position) nextStep.focus({ preventScroll: true })
    }
    nextStep.onclick = () => {
      if (position === 7) begin()
      else manual(position + 1)
    }
    tour.addEventListener('focusin', (event) => {
      if (moving && event.target.closest('.ft-scene')) pauseTour()
    })
    go.onclick = () => {
      if (moving) pauseTour()
      else {
        moving = true
        advance()
      }
    }
    more.addEventListener('toggle', () => {
      if (more.open) pauseTour()
    })
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        pauseTour()
        playSound.pause()
        endLead()
      }
    })
    new IntersectionObserver((items) => {
      if (!items[0].isIntersecting) {
        pauseTour()
        playSound.pause()
        endLead()
      }
    }).observe(tour)
    $('#ft-expand').onclick = () => {
      renderPicture($('#ft-large'), out)
      $('#ft-zoom').showModal()
    }
    $('#ft-zoom').onclose = () => $('#ft-expand').focus({ preventScroll: true })
  })()

  ;(() => {
    // Simulate the arrivals, then evaluate each one with the same Timeline.frame
    // wrapper used by the timing exercise. The clock stays fixed for comparison.
    const rows = [...document.querySelectorAll('#xvp-request .xr-row')]
    const change = $('#xr-change'),
      resetButton = $('#xr-reset')
    function request(switched) {
      const current = switched ? 2 : 1
      $('#xr-current').textContent = current
      rows.forEach((row, i) => {
        const number = i + 1
        const action =
          number > current ? -1 : core.decide(31500, 31500, -1, Number(number !== current))
        const [state, words] =
          action < 0
            ? ['idle', 'Inactive']
            : [
                ['hold', 'Hold'],
                ['present', 'Show'],
                ['discard', 'Discard'],
              ][action]
        row.dataset.state = state
        row.querySelector('.xr-result').textContent = words
      })
      const text =
        $('#engine-note').dataset.engine === 'xvp'
          ? 'This simulation uses XVP’s timing code.'
          : 'This simulation uses simplified timing rules.'
      $('#xr-detail').textContent = switched
        ? 'Both frames are due at 31.500 s. Only the second carries the current request number, so XVP discards the first and shows the second.'
        : text + ' Request 1 is active. Its frame is due now, so XVP can show it.'
      const focused = document.activeElement
      change.disabled = switched
      resetButton.disabled = !switched
      if (focused === (switched ? change : resetButton))
        (switched ? resetButton : change).focus({ preventScroll: true })
    }
    change.addEventListener('click', () => request(true))
    resetButton.addEventListener('click', () => request(false))
    request(false)
  })()

  /* A slowed illustration of a loaded MP4 in xvp-web. Each step represents
   one exchange, not a measured delay. Keep the four examples independent. */
  ;(() => {
    const panel = $('#xvp-map')
    const all = (selector) => [...panel.querySelectorAll(selector)]
    const actions = all('[data-action]')
    const nodes = Object.fromEntries(all('[data-layer]').map((n) => [n.dataset.layer, n]))
    const edges = Object.fromEntries(all('[data-edge]').map((n) => [n.dataset.edge, n]))
    const parts = Object.keys(nodes)
    const title = {},
      defaults = {},
      labels = {}
    for (const [part, node] of Object.entries(nodes)) {
      title[part] = node.querySelector('span:last-child').firstChild.textContent
      defaults[part] = node.querySelector('small').textContent
      node.setAttribute('aria-label', title[part])
    }
    for (const [key, line] of Object.entries(edges))
      labels[key] = line.querySelector('b')?.textContent
    const detail = $('#xm-detail'),
      bar = panel.querySelector('.xm-progress-bar')
    const transport = panel.querySelector('.xm-transport')
    const previous = $('#xm-prev'),
      nextButton = $('#xm-next'),
      auto = $('#xm-auto')
    const screen = panel.querySelector('.xm-screen'),
      picture = screen.querySelector('img')
    const atBell = picture.getAttribute('src')
    const routes = {
      command: ['app', 'adapter'],
      status: ['adapter', 'app'],
      event: ['adapter', 'engine'],
      decision: ['engine', 'adapter'],
      job: ['adapter', 'media'],
      reply: ['media', 'adapter'],
      control: ['adapter', 'output'],
      clock: ['output', 'adapter'],
      stream: ['media', 'output'],
    }
    const roles = {
      app: 'The app sends your request and updates its controls when the player reports a change.',
      engine:
        'The Rust engine tracks your request and uses timestamps to decide which frame is due.',
      adapter:
        'The adapter starts the decoders, reads the browser’s clock and draws the frame the engine chooses.',
      media:
        'XVP’s reader separates the tracks. Decoders turn packets into pictures and sound samples.',
      output:
        'A canvas displays the picture. Web Audio plays the sound and provides a clock for timing the frames.',
    }

    // Player.toggle / Player.tick. The open file already has decoded samples.
    const playSteps = [
      [
        'command',
        'Play',
        'The video is open and paused at 31.5 seconds. You press Play.',
        { app: 'Play pressed', adapter: 'Play requested' },
      ],
      [
        'event',
        'Play',
        'The engine gets your Play request and a reading from the audio clock.',
        { engine: 'Play requested', adapter: 'Reading the clock' },
      ],
      [
        'control',
        'Wake',
        'The adapter asks the browser to start its audio system.',
        { adapter: 'Starting audio', output: 'Audio ready' },
      ],
      [
        'clock',
        'Ready',
        'The adapter checks that the audio clock is running.',
        { adapter: 'Clock ready' },
      ],
    ]
    const pause = [
      [
        'command',
        'Pause',
        'You press Pause just as frame 757 appears.',
        { app: 'Pause pressed', adapter: 'Pause requested' },
      ],
      [
        'clock',
        'Time',
        'The adapter reads the audio clock to find the exact moment you paused.',
        { adapter: 'Reading the clock' },
      ],
      [
        'event',
        'Pause',
        'The engine records Pause and freezes the video at 31.5 seconds.',
        { engine: 'Time frozen', adapter: 'Pause sent' },
      ],
      [
        'decision',
        'Hold',
        'The engine confirms the pause. Decoded frames stay in the queue.',
        { adapter: 'Keep the queue', media: 'Frames kept' },
      ],
      [
        'control',
        'Stop',
        'The adapter stops scheduled sounds. The last picture stays on screen.',
        { adapter: 'Sound stopped', output: 'Frame 757 held', sound: false },
      ],
      [
        'status',
        'Paused',
        'The Play button returns. XVP can resume from the frames it kept.',
        { app: 'Paused · 31.5 s', adapter: 'Paused' },
      ],
    ]
    // Player.selectTrack checks support before replacing the old pair of readers.
    const audio = [
      [
        'command',
        'Audio',
        'You pick the track without music. The old track plays during the check.',
        { app: 'Track 2 chosen', adapter: 'Checking track 2' },
      ],
      [
        'job',
        'Probe',
        'The adapter asks the file reader for the new track’s format.',
        { media: 'Reading track 2' },
      ],
      [
        'reply',
        'AAC',
        'The reader finds AAC audio. The adapter checks for browser support.',
        { media: 'AAC audio', adapter: 'AAC supported' },
      ],
      [
        'event',
        'Check',
        'The adapter tells the engine which audio decoders are available.',
        { adapter: 'Support checked', engine: 'Choosing audio' },
      ],
      [
        'decision',
        'Use',
        'The engine picks the browser’s AAC decoder. The adapter notes the time, 31.5 s.',
        { engine: 'Decoder chosen', adapter: 'Keep 31.5 s' },
      ],
    ]
    const seek = [
      [
        'command',
        'Seek',
        'You jump from 25 to 31.5 seconds while the video is playing.',
        { app: 'Seek to 31.5 s', adapter: 'Jump requested' },
      ],
    ]
    // A track change reuses seek(position). The old segment is disposed first.
    function restart(change) {
      return [
        [
          'job',
          'Cancel',
          change
            ? 'The adapter stops both the video and audio readers.'
            : 'The adapter cancels decoding and clears the old pictures and sound.',
          {
            media: 'Queue cleared',
            adapter: 'Old work cancelled',
            sound: false,
            output: 'Picture held',
          },
        ],
        [
          'event',
          'Seek',
          change
            ? 'The adapter requests the same video time with the new soundtrack.'
            : 'The engine holds at 31.5 seconds and remembers you were playing.',
          { engine: 'Hold at 31.5 s', adapter: 'Waiting for new data' },
        ],
        [
          'decision',
          'ID 2',
          'The engine assigns a new ID so XVP can ignore frames from request 1.',
          { engine: 'Request 2', adapter: 'New request · 2' },
        ],
        [
          'job',
          'Read',
          change
            ? 'Both readers restart at 31.5 seconds with the same video and new audio.'
            : 'The decoder uses an earlier keyframe to rebuild the picture at 31.5 seconds.',
          { media: 'Decoding', adapter: 'Filling the queue' },
        ],
        [
          'reply',
          'Ready',
          'Fresh pictures and sound are ready. The adapter checks the clock again.',
          { media: 'Queue ready', adapter: 'New samples ready' },
        ],
      ]
    }
    function present(change) {
      return [
        [
          'event',
          'Time',
          'The engine compares the playback clock with the timestamps in the queue.',
          { engine: 'Checking time', adapter: 'Clock and timestamps' },
        ],
        [
          'decision',
          'Draw',
          'Frame 757 is due. The engine tells the adapter to show it and schedule sound.',
          { engine: 'Frame 757 due', adapter: 'Draw frame 757' },
        ],
        [
          'stream',
          '',
          'The browser draws the picture and plays the matching sound.',
          {
            media: 'Decoding ahead',
            output: change ? 'Without music' : 'Frame 757',
            picture: 757,
            sound: true,
          },
        ],
        [
          'status',
          'Playing',
          change
            ? 'The app shows track 2. The same scene continues without music.'
            : 'Playback resumes at 31.5 seconds. XVP checks the time on each screen refresh.',
          {
            app: change ? 'Track 2 active' : 'Playing · 31.5 s',
            engine: 'Clock running',
            adapter: 'Playing',
          },
        ],
      ]
    }
    const stories = {
      play: [...playSteps, ...present(false)],
      pause,
      seek: [...seek, ...restart(false), ...present(false)],
      audio: [...audio, ...restart(true), ...present(true)],
    }

    // Materialize the state after each exchange so Back and Next are exact,
    // even when an action interrupts another action in the middle of a flight.
    // Human-readable names for exchanges and the functions behind them.
    const webPath = 'packages/xvp-web/src/'
    const rustPath = 'crates/xvp-core/src/'
    const references = {
      'command:Play': ['Resume the video', 'Player.toggle()', webPath + 'player.ts'],
      'command:Pause': ['Pause the video', 'Player.toggle()', webPath + 'player.ts'],
      'command:Seek': ['Choose a new time', 'Player.seek()', webPath + 'player.ts'],
      'command:Audio': ['Choose track 2', 'Player.selectTrack()', webPath + 'player.ts'],
      'event:Play': ['Remember Play', 'Transport::toggle', 'crates/xvp-web/src/lib.rs'],
      'control:Wake': ['Start Web Audio', 'AudioContext.resume()', webPath + 'player.ts'],
      'clock:Ready': ['Check audio readiness', 'Player.tick()', webPath + 'player.ts'],
      'event:Time': ['Compare timestamps', 'Timeline::frame', rustPath + 'lib.rs'],
      'decision:Draw': ['Select frame 757', 'Presentation::present', rustPath + 'output.rs'],
      'stream:': [
        'Show the frame and play sound',
        'Player.draw() · Player.schedule()',
        webPath + 'player.ts',
      ],
      'status:Playing': ['Update the controls', 'Player.tick()', webPath + 'player.ts'],
      'clock:Time': ['Read the audio clock', 'Player.toggle()', webPath + 'player.ts'],
      'event:Pause': ['Freeze the video time', 'Transport::toggle', 'crates/xvp-web/src/lib.rs'],
      'decision:Hold': ['Keep the waiting frames', 'Player.toggle()', webPath + 'player.ts'],
      'control:Stop': [
        'Stop scheduled audio',
        'OutputQueue::silence',
        'crates/xvp-web/src/output.rs',
      ],
      'status:Paused': ['Show the paused state', 'Player.toggle()', webPath + 'player.ts'],
      'job:Probe': ['Read the audio format', 'inspect()', webPath + 'media.ts'],
      'reply:AAC': ['Check browser support', 'audioConfig() · inspect()', webPath + 'media.ts'],
      'event:Check': ['Report decoder support', 'new DecoderPlan()', webPath + 'media.ts'],
      'decision:Use': ['Select a decoder', 'Player.selectTrack()', webPath + 'player.ts'],
      'job:Cancel': ['Cancel the old work', 'Segment.dispose()', webPath + 'segment.ts'],
      'event:Seek': ['Hold the new position', 'Transport::seek', 'crates/xvp-web/src/lib.rs'],
      'decision:ID 2': ['Assign a request number', 'Timeline::seek', rustPath + 'lib.rs'],
      'job:Read': ['Restart the readers', 'Segment.decode()', webPath + 'segment.ts'],
      'reply:Ready': [
        'Refill the queues',
        'Segment.picture() · Segment.enqueueAudio()',
        webPath + 'segment.ts',
      ],
    }
    const room = $('#xm-room'),
      expand = $('#xm-expand'),
      close = $('#xm-close')
    const log = $('#xm-index'),
      slot = room.querySelector('.xm-slot')
    const anchor = document.createElement('div')
    anchor.setAttribute('aria-hidden', 'true')
    panel.before(anchor)
    const diagramTab = $('#xm-diagram-tab'),
      listTab = $('#xm-list-tab')
    function chooseView(list) {
      if (list && active) halt()
      room.classList.toggle('show-list', list)
      diagramTab.setAttribute('aria-pressed', String(!list))
      listTab.setAttribute('aria-pressed', String(list))
      room.scrollTop = 0
      if (list) markStep()
    }
    diagramTab.addEventListener('click', () => chooseView(false))
    listTab.addEventListener('click', () => chooseView(true))
    function fillIndex(action) {
      $('#xm-index-title').textContent = action.textContent.trim() + ' · ' + steps.length + ' steps'
      log.replaceChildren()
      bar.replaceChildren()
      steps.forEach((s, i) => {
        const item = document.createElement('li')
        const button = document.createElement('button')
        button.type = 'button'
        const badge = document.createElement('span'),
          heading = document.createElement('b'),
          path = document.createElement('small')
        badge.textContent = String(i + 1).padStart(2, '0')
        heading.textContent = s.reference[0]
        path.textContent = title[s.from] + ' → ' + title[s.to]
        button.append(badge, heading, path)
        button.addEventListener('click', () => {
          go(i, false)
          if (room.classList.contains('show-list') && listTab.offsetWidth) {
            chooseView(false)
            diagramTab.focus({ preventScroll: true })
          }
        })
        item.append(button)
        log.append(item)
        const marker = document.createElement('button')
        marker.type = 'button'
        marker.setAttribute('aria-label', 'Step ' + (i + 1) + '. ' + s.reference[0])
        marker.title = i + 1 + ' · ' + s.reference[0]
        marker.addEventListener('click', () => go(i, false))
        bar.append(marker)
      })
    }
    function markStep() {
      const row = log.children[index]
      for (const area of [bar, log]) {
        area.querySelector('[aria-current]')?.removeAttribute('aria-current')
        const item = area.children[index]
        ;(area === log ? item.firstChild : item).setAttribute('aria-current', 'step')
      }
      const [, symbol, file] = steps[index].reference
      $('#xm-symbol').textContent = symbol
      $('#xm-file').textContent = file
      if (room.open && !log.contains(document.activeElement)) {
        const dy = row.getBoundingClientRect().top - log.getBoundingClientRect().top
        if (dy < 0 || dy + row.offsetHeight > log.clientHeight)
          log.scrollTop += dy - (log.clientHeight - row.offsetHeight) / 2
      }
    }
    function makeSteps(key) {
      const isPaused = key === 'play',
        time = key === 'seek' ? '25 s' : '31.5 s'
      let state = {
        app: (isPaused ? 'Paused' : 'Playing') + ' · ' + time,
        engine: isPaused ? 'Clock held' : 'Clock running',
        adapter: isPaused ? 'Ready to play' : 'Playing',
        media: isPaused ? 'Queue ready' : 'Decoding ahead',
        output: key === 'audio' ? 'With music' : key === 'seek' ? 'Frame 601' : 'Frame 757',
        sound: !isPaused,
        picture: key === 'seek' ? 601 : 757,
      }
      return stories[key].map(([edge, word, description, updates]) => {
        const before = state
        state = { ...before, ...updates }
        const [from, to] = routes[edge]
        return {
          edge,
          word,
          description,
          from,
          to,
          before,
          after: state,
          reference: references[edge + ':' + word],
          duration: Math.max(3600, description.length * 52),
        }
      })
    }

    const speedButton = $('#xm-speed'),
      speeds = [1, 1.5, 2, 0.5]
    let pace = 1
    let steps = [],
      index = 0,
      active = false,
      inspecting = false
    let frame = 0,
      lastTime = 0,
      elapsed = 0,
      arrived = false
    function showState(state) {
      for (const part of parts) nodes[part].querySelector('small').textContent = state[part]
      const src = state.picture === 601 ? frames[24] : atBell
      if (picture.getAttribute('src') !== src) picture.src = src
      screen.classList.toggle('audible', state.sound)
    }
    function explain(name, text, counter) {
      const header = document.createElement('div'),
        strong = document.createElement('b')
      strong.textContent = name
      header.append(strong)
      if (counter) {
        const n = document.createElement('span')
        n.textContent = counter
        header.append(n)
      }
      const p = document.createElement('p')
      p.textContent = text
      detail.replaceChildren(header, p)
    }
    function clearRoute() {
      for (const part of parts) {
        const node = nodes[part]
        node.setAttribute('aria-pressed', 'false')
        node.classList.remove('sending', 'receiving', 'received')
      }
      for (const [key, edge] of Object.entries(edges)) {
        edge.classList.remove('passing')
        if (labels[key]) edge.querySelector('b').textContent = labels[key]
        edge.style.removeProperty('--flight')
      }
    }
    function buttons() {
      panel.classList.toggle('xm-running', active)
      previous.disabled = index === 0
      nextButton.disabled = index === steps.length - 1
      const end = index === steps.length - 1 && elapsed >= steps[index]?.duration
      auto.textContent = active
        ? 'Freeze animation'
        : end
          ? 'Replay animation'
          : reduced.matches
            ? 'Auto-advance'
            : 'Resume animation'
    }
    function halt() {
      cancelAnimationFrame(frame)
      frame = 0
      lastTime = 0
      active = false
      buttons()
    }
    function inspect(part) {
      halt()
      inspecting = true
      clearRoute()
      panel.classList.remove('xm-tracing')
      screen.hidden = true
      nodes[part].setAttribute('aria-pressed', 'true')
      for (const key of parts) nodes[key].querySelector('small').textContent = defaults[key]
      explain(title[part], roles[part])

      if (!steps.length) {
        delete panel.dataset.story
        delete panel.dataset.step
      }
      transport.hidden = bar.hidden = !steps.length
      buttons()
      if (steps.length) auto.textContent = 'Return to step ' + (index + 1)
      else actions.forEach((a) => a.setAttribute('aria-pressed', 'false'))
    }
    function draw() {
      const current = steps[index],
        line = edges[current.edge]
      const travel = Math.min(1, elapsed / 1200)
      if (!arrived && (travel === 1 || reduced.matches)) {
        arrived = true
        showState(current.after)
        nodes[current.to].classList.add('received')
      }
      line.style.setProperty('--flight', (reduced.matches ? 100 : 100 * travel) + '%')
      const fraction = elapsed / current.duration
      bar.children[index].style.setProperty(
        '--fill',
        (reduced.matches ? 100 : 100 * fraction) + '%',
      )
    }
    function advance(time) {
      if (!active) return
      if (lastTime) elapsed += pace * Math.min(time - lastTime, 100)
      lastTime = time
      if (elapsed >= steps[index].duration) {
        if (index + 1 < steps.length) {
          go(index + 1, true)
          return
        }
        halt()
      }
      draw()
      if (active) frame = requestAnimationFrame(advance)
    }
    function go(target, animate) {
      const focused = document.activeElement
      cancelAnimationFrame(frame)
      frame = 0
      lastTime = 0
      inspecting = false
      index = target
      active = animate
      elapsed = animate ? 0 : steps[index].duration
      arrived = false
      clearRoute()
      panel.classList.add('xm-tracing')
      const current = steps[index],
        line = edges[current.edge]
      markStep()
      panel.dataset.step = String(index + 1)
      panel.dataset.story = actions.find(
        (a) => a.getAttribute('aria-pressed') === 'true',
      ).dataset.action
      nodes[current.from].classList.add('sending')
      nodes[current.to].classList.add('receiving')
      if (current.word) line.querySelector('b').textContent = current.word
      line.classList.add('passing')
      screen.hidden = transport.hidden = bar.hidden = false
      if (animate && !reduced.matches) showState(current.before)
      ;[...bar.children].forEach((el, i) => {
        el.style.setProperty('--fill', i < index ? '100%' : '0%')
        el.classList.toggle('current', i === index)
      })
      explain(
        title[current.from] + ' → ' + title[current.to],
        current.description,
        index + 1 + ' / ' + steps.length,
      )
      buttons()
      if (
        (focused === nextButton && nextButton.disabled) ||
        (focused === previous && previous.disabled)
      )
        auto.focus({ preventScroll: true })
      draw()
      if (active) frame = requestAnimationFrame(advance)
    }
    function launch(action, animate) {
      steps = makeSteps(action.dataset.action)
      actions.forEach((a) => a.setAttribute('aria-pressed', String(a === action)))
      fillIndex(action)
      go(0, animate)
    }
    actions.forEach((action) =>
      action.addEventListener('click', () => launch(action, !reduced.matches)),
    )
    expand.addEventListener('click', () => {
      if (!steps.length) launch(actions[0], false)
      else if (inspecting) go(index, false)
      else if (active) halt()
      const st = getComputedStyle(panel)
      anchor.style.height =
        panel.offsetHeight + parseFloat(st.marginTop) + parseFloat(st.marginBottom) + 'px'
      slot.append(panel)
      chooseView(false)
      room.showModal()
      room.scrollTop = 0
      markStep()
    })
    close.addEventListener('click', () => room.close())
    room.addEventListener('close', () => {
      if (active) halt()
      chooseView(false)
      anchor.after(panel)
      anchor.style.height = ''
      expand.focus({ preventScroll: true })
    })
    for (const part of parts) nodes[part].addEventListener('click', () => inspect(part))
    previous.addEventListener('click', () => go(Math.max(0, index - 1), false))
    nextButton.addEventListener('click', () => go(Math.min(steps.length - 1, index + 1), false))
    speedButton.addEventListener('click', () => {
      pace = speeds[(speeds.indexOf(pace) + 1) % speeds.length]
      speedButton.textContent = pace + '×'
      speedButton.setAttribute('aria-label', 'Animation speed, ' + pace + '×. Change speed')
    })
    auto.addEventListener('click', () => {
      if (inspecting) {
        go(index, false)
        return
      }
      if (active) {
        halt()
        return
      }
      if (elapsed >= steps[index].duration) {
        go((index + 1) % steps.length, true)
        return
      }
      active = true
      buttons()
      frame = requestAnimationFrame(advance)
    })
    document.addEventListener('visibilitychange', () => {
      if (document.hidden && active) halt()
    })
    new IntersectionObserver((changes) => {
      if (!changes[0].isIntersecting && active) halt()
    }).observe(panel)
    reduced.addEventListener('change', () => {
      if (active) go(index, false)
    })
    inspect('adapter')
  })()
})()
;(() => {
  const $ = (s) => document.querySelector(s),
    $$ = (s) => Array.from(document.querySelectorAll(s))
  const movies = $$('video')
  for (const el of movies) {
    el.addEventListener('play', () => {
      for (const other of movies) if (el !== other) other.pause()
      const loop = $('#bm-run')
      if (loop.textContent === 'Pause') loop.click()
    })
  }
  const onscreen = new IntersectionObserver((entries) => {
    for (const e of entries) if (!e.isIntersecting) e.target.pause()
  })
  movies.forEach((v) => onscreen.observe(v))
  const chapters = $$('article>section'),
    bar = $('.mobile-index'),
    menu = bar.querySelector('details')
  const links = $$('.reader .section-nav a'),
    currentTitle = $('.section-current'),
    rail = $('.rail')
  const progress = menu.querySelector('.section-count')
  let activeChapter
  function scrollspy() {
    const threshold = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) + 32
    const current =
      chapters.findLast((c) => c.getBoundingClientRect().top <= threshold) || chapters[0]
    if (activeChapter === current.id) return
    activeChapter = current.id
    for (const a of links) {
      if (a.hash === '#' + current.id) a.setAttribute('aria-current', 'location')
      else a.removeAttribute('aria-current')
    }
    const link = rail.querySelector('[aria-current]')
    currentTitle.textContent = link.textContent
    progress.textContent = chapters.indexOf(current) + 1 + ' of ' + chapters.length
    // A list taller than the window follows the text, unless the reader is using it.
    if (rail.scrollHeight > rail.clientHeight && !rail.contains(document.activeElement)) {
      const box = rail.getBoundingClientRect(),
        row = link.getBoundingClientRect()
      if (row.top < box.top || row.bottom > box.bottom)
        rail.scrollTop += (row.top + row.bottom - box.top - box.bottom) / 2
    }
  }
  let updateChapter = false
  window.addEventListener(
    'scroll',
    () => {
      if (updateChapter) return
      updateChapter = true
      requestAnimationFrame(() => {
        updateChapter = false
        scrollspy()
      })
    },
    { passive: true },
  )
  window.addEventListener('resize', scrollspy)
  scrollspy()

  // On small screens the chapters open over the text and close when they are done.
  menu.addEventListener('click', (e) => {
    const link = e.target.closest('a')
    if (!link) return
    menu.open = false
    const title = $(link.hash + ' h2')
    title.tabIndex = -1
    // The browser drops the focus when it goes to a chapter, so set it after that.
    setTimeout(() => title.focus({ preventScroll: true }))
  })
  document.addEventListener('pointerdown', (e) => {
    if (menu.open && !menu.contains(e.target)) menu.open = false
  })
  // Mobile WebKit focuses main before it sends the tap on a link, so only a visible focus counts.
  document.addEventListener('focusin', (e) => {
    if (menu.open && !menu.contains(e.target) && e.target.matches(':focus-visible'))
      menu.open = false
  })
  menu.addEventListener('toggle', () => {
    if (!menu.open) return
    const list = menu.querySelector('nav')
    // Below the picture there may be too little room for the list, so bring its bar to the top.
    if (
      getComputedStyle(list).position === 'absolute' &&
      list.getBoundingClientRect().bottom > innerHeight
    )
      window.scrollBy({
        top: bar.getBoundingClientRect().top - $('.site-header').getBoundingClientRect().bottom,
        behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth',
      })
  })
  menu.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !menu.open) return
    menu.open = false
    menu.querySelector('summary').focus()
  })

  const search = $('#lookup'),
    blocks = $$('#terms details'),
    allTerms = $$('#terms dl>div')
  const norm = (s) =>
    s
      .toLowerCase()
      .normalize('NFKD')
      .replace(/\+/g, 'plus')
      .replace(/[^a-z0-9]/g, '')
  const clear = $('#clear-terms')
  let records
  const index = () =>
    (records ??= blocks.map((block) => ({
      block,
      dl: block.querySelector('dl'),
      label: norm(block.dataset.group),
      rows: [...block.querySelectorAll('dl>div')].map((row) => {
        const title = row.querySelector('dt').textContent,
          body = row.querySelector('dd').textContent
        const aliases = [title, ...row.dataset.aliases.split('|')].filter(Boolean)
        if (title === 'DTS audio') aliases.push('DTS')
        if (title === 'SRT transport') aliases.push('SRT')
        return {
          row,
          names: aliases.map(norm),
          explanation: norm(body),
          words: (aliases.join(' ') + ' ' + body).toLowerCase().split(/[^a-z0-9]+/),
        }
      }),
    })))
  let prior = '',
    saved = []
  function clearSearch() {
    search.value = ''
    refilter()
    search.focus({ preventScroll: true })
  }
  clear.addEventListener('click', clearSearch)
  search.addEventListener('keydown', (ev) => {
    if (ev.key === 'Escape' && search.value) {
      ev.preventDefault()
      clearSearch()
    }
  })
  function rank(entry, term, category) {
    if (!term) return 1
    if (entry.names.includes(term)) return 5
    if (entry.names.some((name) => name.startsWith(term))) return 4
    if (term.length <= 2) return entry.words.some((word) => word.startsWith(term)) ? 2 : 0
    if (entry.names.some((name) => name.includes(term))) return 3
    return entry.explanation.includes(term) ? 2 : category.includes(term) ? 1 : 0
  }
  function filter() {
    const term = search.value.trim() === 'MB/s' ? 'megabytespersecond' : norm(search.value)
    clear.hidden = !search.value
    if (term && !prior) saved = blocks.filter((block) => block.open)
    let count = 0
    for (const record of index()) {
      const { block, rows, dl, label } = record
      let hits = 0
      for (const entry of rows) {
        entry.weight = rank(entry, term, label)
        if (entry.row.hidden !== !entry.weight) entry.row.hidden = !entry.weight
        entry.row.toggleAttribute('data-best', entry.weight === 5)
        if (entry.weight) hits++
      }
      const sorted = [...rows].sort((a, b) => b.weight - a.weight)
      record.weight = sorted[0].weight
      if (sorted.some((item, i) => dl.children[i] !== item.row))
        dl.append(...sorted.map((x) => x.row))
      count += hits
      block.hidden = hits === 0
      block.querySelector('small').textContent = hits + (hits === 1 ? ' term' : ' terms')
      if (term && block.open !== hits > 0) block.open = hits > 0
      else if (!term && prior) block.open = saved.includes(block)
    }
    const parent = $('#terms'),
      ordered = [...records].sort((a, b) => b.weight - a.weight).map((x) => x.block)
    if (ordered.some((el, i) => parent.children[i] !== el)) parent.append(...ordered)
    parent.dispatchEvent(new Event('filtered'))
    $('#count').textContent = term
      ? count + ' of ' + allTerms.length + ' terms'
      : allTerms.length + ' terms in ' + blocks.length + ' topics'
    $('#empty').hidden = count > 0
    prior = term
  }
  function refilter() {
    const searchBar = $('#glossary search').getBoundingClientRect()
    const first = $('#terms').getBoundingClientRect().top
    const gap = first - searchBar.bottom
    filter()
    if (gap < 0 && searchBar.top < 110) window.scrollBy({ top: gap - 8, behavior: 'instant' })
  }
  search.addEventListener('focus', index, { once: true })
  search.addEventListener('input', refilter)
  if (search.value) filter()
  else $('#count').textContent = allTerms.length + ' terms in ' + blocks.length + ' topics'
  function revealTerm() {
    const id = location.hash.slice(1)
    if (!id.startsWith('def-')) return
    const target = document.getElementById(id)
    if (!target || !target.closest('#terms')) return
    if (search.value) {
      search.value = ''
      filter()
    }
    target.closest('details').open = true
    target.scrollIntoView({ block: 'start', behavior: 'instant' })
  }
  window.addEventListener('hashchange', revealTerm)
  if (location.hash.startsWith('#def-')) revealTerm()

  let wasOpen = []
  window.addEventListener('beforeprint', () => {
    wasOpen = $$('main details[open]')
    for (const d of $$('main details')) d.open = true
  })
  window.addEventListener('afterprint', () => {
    for (const d of $$('main details')) d.open = wasOpen.includes(d)
  })
})()

/* Enhance the local track selectors. Native selects remain the source of truth
   and the fallback in browsers without top-layer popover support. */
;(() => {
  const ranges = document.querySelectorAll('input[type="range"]:not(#quality-wipe)')
  for (const range of ranges) {
    const update = () => {
      const t = (range.valueAsNumber - Number(range.min)) / (Number(range.max) - Number(range.min))
      const fill = (100 * t).toFixed(3) + '%'
      if (range.style.getPropertyValue('--progress') !== fill)
        range.style.setProperty('--progress', fill)
    }
    update()
    range.addEventListener('input', update)
    // The seek stepper and the simulation resets also change range values.
    range.closest('figure').addEventListener('click', update)
    window.addEventListener('pageshow', update)
  }
})()

;(() => {
  const $ = (s) => document.querySelector(s)
  const rows = [...document.querySelectorAll('#terms dl>div')]
  const words = new Map()
  const key = (s) => s.toLowerCase().replace(/[‑‐]/g, '-')
  const names = new Map()
  for (const row of rows) {
    const name = row.querySelector('dt').textContent
    names.set(row.id, name)
    for (const word of [name, ...row.dataset.aliases.split('|')])
      if (word) words.set(key(word), row)
  }
  // Match complete expressions first. In particular, keep AC-3 separate from E-AC-3.
  // Read only the possible next letters of a term, keeping the longest complete match.
  const trie = Object.create(null)
  for (const name of words.keys()) {
    let node = trie
    for (const c of name) node = node[c] ??= Object.create(null)
    node.done = true
  }
  function* matches(str) {
    const lower = key(str),
      word = /[a-z0-9_]/
    for (let i = 0; i < lower.length; i++) {
      if (i && word.test(lower[i - 1])) continue
      let node = trie,
        end = 0
      for (let j = i; j < lower.length; j++) {
        node = node[lower[j]]
        if (!node) break
        if (node.done && (j + 1 === lower.length || !word.test(lower[j + 1]))) end = j + 1
      }
      if (end) {
        yield [i, str.slice(i, end)]
        i = end - 1
      }
    }
  }
  const skip = new Set([
    'video',
    'ms',
    'fps',
    'audio',
    'fit',
    'fill',
    'stretch',
    'cc',
    'seek',
    'frame',
    'frames',
    'pixel',
    'pixels',
    'track',
    'tracks',
    'queue',
    'queues',
    'buffer',
    'buffers',
    'packet',
    'packets',
    'xvp',
  ])
  const simple = new Set([
    'take',
    'pan',
    'ice',
    'arc',
    'wave',
    'par',
    'mos',
    'pip',
    'bit',
    'tint',
    'fit',
    'fill',
    'stretch',
    'track',
    'tracks',
    'ms',
    'stops',
    'video',
    'audio',
    'fit',
    'fill',
    'stretch',
    'cc',
    'ms',
    'mp',
    'gain',
    'seek',
    'player',
  ])
  const byId = (id) => document.getElementById(id)
  const popupOK = 'showPopover' in HTMLElement.prototype
  if (!popupOK) return
  const mark = (term, label) => {
    const el = document.createElement('button')
    el.type = 'button'
    el.textContent = label
    el.className = 'term-link'
    el.dataset.def = term.id
    el.setAttribute('aria-haspopup', 'dialog')
    el.setAttribute('aria-controls', 'term-card')
    el.setAttribute('aria-expanded', 'false')
    return el
  }
  function linkText(host, seen, kind, max) {
    const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT)
    const nodes = []
    while (walker.nextNode()) {
      const n = walker.currentNode
      if (
        !n.parentElement.closest(
          'button,a,pre,code,svg,style,script,cite,input,summary,.experiment,.coda',
        )
      )
        nodes.push(n)
    }
    let count = 0
    for (const node of nodes) {
      const str = node.nodeValue,
        frag = document.createDocumentFragment()
      let cursor = 0
      for (const [start, value] of matches(str)) {
        const token = key(value),
          definition = words.get(token)
        if (!definition || seen.has(definition.id)) continue
        const bold = node.parentElement.closest('strong') !== null
        if (!bold) {
          if (token === 'mb' && value !== 'MB') continue
          if ((token === 'bit' || token === 'bits') && str[start - 1] === '-') continue
          if (key(value) === 'mb/s' && value !== 'MB/s') continue
          if (
            simple.has(token) ||
            (kind === 'story' && skip.has(token)) ||
            (kind === 'extra' &&
              ['pixels', 'frame', 'frames', 'fps', 'video', 'mp4'].includes(token))
          )
            continue
          if (
            kind === 'definition' &&
            ['frames', 'frame', 'track', 'tracks', 'pixels', 'pixel', 'xvp', 'fps'].includes(token)
          )
            continue
          if (token === 'decoder' && str.slice(Math.max(start - 9, 0), start).includes('hardware'))
            continue
        }
        if (['fit', 'fill', 'stretch'].includes(token) && value[0] === value[0].toLowerCase())
          continue
        if (token === 'xvp' && kind !== 'story') continue
        if (value.length > 38 || (count >= max && !bold)) continue
        frag.append(str.slice(cursor, start), mark(definition, value))
        cursor = start + value.length
        seen.add(definition.id)
        count++
      }
      if (cursor) {
        frag.append(str.slice(cursor))
        node.replaceWith(frag)
      }
    }
  }
  for (const chapter of document.querySelectorAll('article>section:not(#glossary)')) {
    const seen = new Set()
    for (const area of chapter.querySelectorAll(
      ':scope>p,:scope>details.deeper,:scope .rows dt,:scope .rows dd',
    )) {
      if (area.tagName === 'DETAILS') {
        const more = new Set()
        for (const para of area.querySelectorAll(':scope>p,:scope>ul>li'))
          linkText(para, more, 'extra', 4)
      } else linkText(area, seen, 'story', 3)
    }
  }
  const ready = new WeakSet()
  function prepare(row) {
    if (ready.has(row)) return
    ready.add(row)
    linkText(row.querySelector('dd'), new Set([row.id]), 'definition', 3)
    const dt = row.querySelector('dt')
    dt.replaceChildren(mark(row, names.get(row.id)))
  }
  for (const block of document.querySelectorAll('#terms details')) {
    const enhance = () => {
      if (block.open) for (const row of block.querySelectorAll('dl>div:not([hidden])')) prepare(row)
    }
    block.addEventListener('toggle', enhance)
    enhance()
  }
  $('#terms').addEventListener('filtered', () => {
    for (const row of document.querySelectorAll('#terms details[open] dl>div:not([hidden])'))
      prepare(row)
  })
  const pop = document.createElement('div')
  pop.popover = 'manual'
  pop.id = 'term-card'
  pop.setAttribute('role', 'dialog')
  pop.setAttribute('aria-labelledby', 'term-name')
  pop.setAttribute('aria-describedby', 'term-meaning')
  pop.innerHTML =
    '<div class="tc-head"><button type="button" aria-label="Back to previous definition" class="tc-back" hidden><svg aria-hidden="true" viewBox="0 0 24 24"><path d="M19 12H5m7-7-7 7 7 7"/></svg>Back</button><span></span><button type="button" class="tc-copy" aria-label="Copy link to definition" title="Copy link to definition"><svg aria-hidden="true" viewBox="0 0 24 24"><path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7.1-7.1L11.8 5m2.2 6a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7.1 7.1l1.6-1.6"/></svg></button><button class="tc-close" aria-label="Close definition" type="button"><svg aria-hidden="true" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6 6 18"/></svg></button></div><b id="term-name" tabindex="-1" aria-describedby="term-meaning"></b><p id="term-meaning"></p><div class="tc-related"></div><span class="sr-only copy-status" role="status"></span><input aria-label="Link to this definition" hidden readonly class="tc-url">'
  $('.reader').append(pop)
  const close = pop.querySelector('.tc-close'),
    back = pop.querySelector('.tc-back'),
    topic = pop.querySelector('.tc-head span')
  const title = $('#term-name'),
    meaning = $('#term-meaning'),
    related = pop.querySelector('.tc-related')
  let owner,
    stack = [],
    copyTimer
  const copy = pop.querySelector('.tc-copy'),
    copyMark = copy.innerHTML,
    status = pop.querySelector('.copy-status'),
    url = pop.querySelector('.tc-url')
  const resetCopy = () => {
    clearTimeout(copyTimer)
    copy.innerHTML = copyMark
    copy.classList.remove('copied')
    status.textContent = ''
    url.hidden = true
  }
  copy.onclick = async () => {
    const id = stack.at(-1),
      href = new URL('#' + id, location.href).href
    try {
      await navigator.clipboard.writeText(href)
      if (stack.at(-1) !== id) return
      status.textContent = 'Link copied'
      copy.innerHTML =
        '<svg aria-hidden="true" viewBox="0 0 24 24"><path d="m4 12 5 5L20 6"/></svg>'
      copy.classList.add('copied')
      clearTimeout(copyTimer)
      copyTimer = setTimeout(resetCopy, 2000)
    } catch {
      if (stack.at(-1) !== id) return
      url.value = href
      url.hidden = false
      place()
      url.focus({ preventScroll: true })
      url.select()
    }
  }
  function place() {
    if (!owner || !pop.matches(':popover-open')) return
    const rect = owner.getBoundingClientRect(),
      nav = $('.mobile-index').getBoundingClientRect()
    const trail = $('.site-header').getBoundingClientRect().bottom
    let inset = nav.top <= trail + 1 && nav.height ? nav.bottom + 8 : trail + 10
    if (owner.closest('#terms')) {
      const bar = $('#glossary search'),
        bounds = bar.getBoundingClientRect()
      if (getComputedStyle(bar).position === 'sticky' && bounds.top <= inset + 1)
        inset = bounds.bottom + 4
    }
    const limit =
      innerHeight -
      (parseFloat(getComputedStyle(document.documentElement).scrollPaddingBottom) || 0)
    if (rect.bottom < inset || rect.top >= limit) {
      pop.hidePopover()
      return
    }
    const above = rect.top - inset - 10,
      below = limit - rect.bottom - 20
    const flip = below < pop.scrollHeight + 2 && above > below
    // In short windows use the side opposite the word so the sticky actions
    // don't consume all the space available for the definition.
    const width = document.documentElement.clientWidth
    const beside = width > innerHeight && Math.max(above, below) < Math.min(190, pop.scrollHeight)
    const left = beside ? (rect.left + rect.width / 2 > width / 2 ? 0 : width) : rect.left - 20
    pop.style.setProperty('--anchor-x', left + 'px')
    pop.style.setProperty('--card-width', pop.offsetWidth + 'px')
    const room = limit - inset - 10
    pop.style.maxHeight =
      Math.max(90, beside ? room : Math.min(room, Math.max(above, below))) + 'px'
    pop.style.top =
      (beside
        ? inset
        : Math.max(
            inset,
            Math.min(
              limit - pop.offsetHeight - 8,
              flip ? rect.top - 10 - pop.offsetHeight : rect.bottom + 10,
            ),
          )) + 'px'
  }
  const relations = JSON.parse($('#related-terms').textContent)
  function render(keyboard) {
    const id = stack.at(-1),
      row = byId(id)
    prepare(row)
    resetCopy()
    back.hidden = stack.length < 2
    topic.textContent = row.closest('details').dataset.group
    title.textContent = names.get(id)
    meaning.replaceChildren(...row.querySelector('dd').cloneNode(true).childNodes)
    related.replaceChildren()
    const refs = (relations[id] || []).filter(
      (other) => !stack.includes(other) && !meaning.querySelector('[data-def="' + other + '"]'),
    )
    if (refs.length) {
      const label = document.createElement('span')
      label.textContent = 'See also'
      related.append(label)
      for (const other of refs.slice(0, 2)) related.append(mark(byId(other), names.get(other)))
      if (refs.length > 2) {
        const more = document.createElement('button')
        more.type = 'button'
        more.textContent = 'More'
        more.className = 'tc-reveal'
        more.setAttribute('aria-label', 'Show ' + (refs.length - 2) + ' more related terms')
        related.append(more)
        more.onclick = (e) => {
          const others = refs.slice(2).map((i) => mark(byId(i), names.get(i)))
          more.replaceWith(...others)
          for (const el of others)
            for (const attr of ['aria-controls', 'aria-haspopup', 'aria-expanded'])
              el.removeAttribute(attr)
          place()
          if (!e.detail) others[0].focus({ preventScroll: true })
        }
      }
    }
    for (const button of pop.querySelectorAll('.term-link')) {
      button.removeAttribute('aria-haspopup')
      button.removeAttribute('aria-controls')
      button.removeAttribute('aria-expanded')
    }
    if (!pop.matches(':popover-open')) pop.showPopover({ source: owner })
    pop.scrollTop = 0
    place()
    if (owner && keyboard) title.focus({ preventScroll: true })
  }
  function hide(returnFocus = false) {
    if (!owner) return
    const anchor = owner
    pop.hidePopover()
    if (returnFocus) anchor.focus({ preventScroll: true })
  }
  pop.addEventListener('beforetoggle', (e) => {
    if (e.newState === 'closed') {
      owner?.setAttribute('aria-expanded', 'false')
      owner = null
      stack = []
    }
  })
  document.addEventListener('click', (e) => {
    const trigger = e.target.closest('.term-link')
    if (!trigger) return
    if (owner === trigger) {
      hide()
      return
    }
    if (!pop.contains(trigger)) {
      hide()
      owner = trigger
      trigger.setAttribute('aria-expanded', 'true')
    }
    if (stack.includes(trigger.dataset.def))
      stack = stack.slice(0, stack.indexOf(trigger.dataset.def))
    stack.push(trigger.dataset.def)
    render(e.detail === 0)
  })
  close.onclick = () => hide(true)
  back.onclick = (e) => {
    if (stack.length > 1) {
      stack.pop()
      render(e.detail === 0)
    }
  }
  const dismissOutside = (e) => {
    if (owner && !owner.contains(e.target) && !pop.contains(e.target)) hide()
  }
  document.addEventListener('pointerdown', dismissOutside, true)
  document.addEventListener('focusin', dismissOutside)
  document.addEventListener('keydown', (e) => {
    if (!owner) return
    if (e.key === 'Escape') {
      e.preventDefault()
      hide(true)
    }
    // Start with the definition, then offer the header actions before related terms.
    if (e.key === 'Tab' && e.target === title) {
      e.preventDefault()
      if (e.shiftKey) hide(true)
      else (back.hidden ? copy : back).focus({ preventScroll: true })
      return
    }
    if (e.key === 'Tab' && pop.contains(e.target)) {
      const links = [...pop.querySelectorAll('button:not([hidden]),input:not([hidden])')]
      if (e.target === (e.shiftKey ? links[0] : links.at(-1))) {
        e.preventDefault()
        hide(true)
      }
    }
  })
  window.addEventListener('scroll', place, { passive: true })
  window.addEventListener('resize', place)
  $('#lookup').addEventListener('input', () => hide())
})()
