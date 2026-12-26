;(() => {
  const root = document.querySelector('#artwork')
  const asset = root.querySelector('#asset')
  const surface = root.querySelector('#surface')
  const art = root.querySelector('#art')
  const scale = root.querySelector('.scale')
  const widths = Array.from(scale.querySelectorAll('button'))
  const offline = location.protocol === 'file:'
  const mono = ['White', 'Ink']
  const full = ['Mint and soft white', 'Teal and ink']
  const horizontal = '1328 × 400'
  const symbol = '1200 × 1000'
  const square = '1024 × 1024'
  const choices = {
    lockup: {
      files: ['lockup-on-dark', 'lockup-on-light'],
      colors: full,
      pixels: horizontal,
      widths: [80, 160],
      tip: 'Use in headers at 80 px or wider. For less space, use the symbol.',
    },
    mono: {
      files: ['lockup-white', 'lockup-ink'],
      colors: mono,
      pixels: horizontal,
      widths: [80, 160],
      tip: 'Use for one-ink printing. Keep the logo at least 80 px wide.',
    },
    stacked: {
      files: ['stacked-on-dark', 'stacked-on-light'],
      colors: full,
      pixels: '980 × 1000',
      widths: [80, 120],
      tip: 'Use on square covers and posters. Keep the letters legible.',
    },
    mark: {
      files: ['mark', 'mark-teal'],
      colors: ['Mint', 'Teal'],
      pixels: symbol,
      widths: [16, 32],
      tip: 'Use where the name is clear. Minimum width is 16 px.',
    },
    single: {
      files: ['mark-white', 'mark-ink'],
      colors: mono,
      pixels: symbol,
      widths: [16, 32],
      tip: 'Use for one-ink printing at 16 px or wider.',
    },
    wordmark: {
      files: ['wordmark-white', 'wordmark-ink'],
      colors: mono,
      pixels: '980 × 380',
      widths: [80, 120],
      tip: 'Use when Flow appears nearby. In text, type XVP.',
    },
    app: {
      files: ['app'],
      colors: ['Mint on deep green'],
      pixels: square,
      widths: [32, 64],
      tip: 'Use for the default app icon. Let the system mask the corners.',
    },
    darkIcon: {
      files: ['app-dark'],
      colors: ['Mint on #071714'],
      pixels: square,
      widths: [32, 64],
      tip: 'Use for iOS dark mode. Keep the default alignment.',
    },
    tinted: {
      files: ['app-tinted'],
      colors: ['White on #161616'],
      pixels: square,
      widths: [32, 64],
      tip: 'Use for tinted iOS icons. The system adds color.',
    },
    favicon: {
      files: ['favicon'],
      colors: ['Mint on deep green'],
      pixels: '32 × 32',
      widths: [16, 32],
      tip: 'Use in browser tabs. For saved pages, use the 180 px Web icon.',
    },
  }

  function preview(index) {
    widths.forEach((button, i) => button.setAttribute('aria-pressed', String(i === index)))
    art.classList.toggle('measured', index > 0)
    if (index) art.style.width = choices[asset.value].widths[index - 1] + 'px'
    else art.style.removeProperty('width')
  }

  function update(reset = true) {
    const choice = choices[asset.value]
    const fixed = choice.files.length === 1
    const n = surface.value === 'light' && !fixed ? 1 : 0
    const variant = choice.files[n]
    const backdrop = fixed
      ? asset.value === 'favicon'
        ? 'Transparent corners'
        : 'Opaque tile'
      : 'Transparent'
    const name = asset.selectedOptions[0].text
    art.src = 'svg/' + variant + '.svg'
    art.alt = 'XVP ' + name + ', ' + choice.colors[n].toLowerCase()
    art.parentElement.classList.toggle('light', surface.value === 'light')
    root.querySelector('#advice').textContent = choice.tip
    root.querySelector('#colors').textContent = choice.colors[n] + ' · ' + backdrop
    root.querySelector('#dimensions').textContent = 'PNG · ' + choice.pixels + ' px'
    document.querySelector('#surface-label').textContent = fixed
      ? 'Preview background'
      : 'Background'
    choice.widths.forEach((value, i) => {
      widths[i + 1].textContent = value + ' px'
    })
    if (reset) preview(0)
    for (const ext of ['svg', 'png']) {
      const link = document.getElementById(ext)
      link.href = ext + '/' + variant + '.' + ext
      if (offline) {
        link.removeAttribute('download')
        link.target = '_blank'
        link.rel = 'noopener'
        link.textContent = ext.toUpperCase() + ' ↗'
      } else link.download = 'xvp-' + variant + '.' + ext
      link.setAttribute(
        'aria-label',
        (offline ? 'Open ' : 'Download ') +
          ext.toUpperCase() +
          ' · ' +
          name +
          ' · ' +
          choice.colors[n],
      )
    }
  }

  function restore() {
    const query = new URLSearchParams(location.search)
    const value = query.get('art')
    asset.value = Object.hasOwn(choices, value) ? value : 'lockup'
    surface.value = query.get('surface') === 'light' ? 'light' : 'dark'
    update()
  }

  function choose(event) {
    update(event.target === asset)
    // Local file URLs cannot reliably replace their query string.
    if (!offline) {
      const url = new URL(location.href)
      url.searchParams.set('art', asset.value)
      url.searchParams.set('surface', surface.value)
      url.hash = 'artwork'
      history.replaceState(null, '', url)
    }
  }
  if (offline) {
    root.querySelector('.formats p').textContent = 'Files open in a new tab. Use Save As.'
    const master = root.querySelector('a[href="master.svg"]')
    master.removeAttribute('download')
    master.target = '_blank'
    master.rel = 'noopener'
    master.textContent = 'Open master SVG · horizontal on dark ↗'
    master.setAttribute('aria-label', 'Open master SVG · horizontal on dark · new tab')
  }
  for (const link of document.querySelectorAll('.example-link')) {
    const params = new URLSearchParams(link.search)
    const title = link.firstChild.textContent.trim()
    link.setAttribute('aria-label', title + ' on ' + params.get('surface'))
    // A link to the current file can change just its fragment without reloading.
    if (offline && link.search === location.search) link.addEventListener('click', restore)
  }
  restore()
  window.addEventListener('pageshow', (event) => {
    if (event.persisted) update(false)
  })
  if (!offline)
    window.addEventListener('popstate', () => {
      const params = new URLSearchParams(location.search)
      if (
        asset.value !== (params.get('art') || 'lockup') ||
        surface.value !== (params.get('surface') || 'dark')
      )
        restore()
    })
  asset.addEventListener('change', choose)
  surface.addEventListener('change', choose)
  widths.forEach((button, i) => button.addEventListener('click', () => preview(i)))
  scale.hidden = false

  const index = document.querySelector('.guide-index')
  document.documentElement.classList.add('gallery-ready')
  const links = Array.from(index.querySelectorAll('a'))
  const sections = links.map((link) => document.querySelector(link.hash))
  let active
  function position() {
    const bottom = window.scrollY + window.innerHeight >= document.documentElement.scrollHeight - 2
    const top = (parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0) + 18
    let current = Math.max(
      0,
      sections.findLastIndex((section) => section.getBoundingClientRect().top <= top),
    )
    if (bottom) {
      // On a tall screen a platform link can reach the scroll limit before the heading reaches the top.
      const target = document.querySelector(':target')
      const chosen = links.findLastIndex((link) => target?.closest(link.hash))
      current =
        chosen >= 0 && target.getBoundingClientRect().top >= top - 20 ? chosen : sections.length - 1
    }
    if (links[current] === active) return
    active?.removeAttribute('aria-current')
    active = links[current]
    active.setAttribute('aria-current', 'location')
  }
  window.addEventListener('scroll', position, { passive: true })
  window.addEventListener('resize', position)
  window.addEventListener('pageshow', position)
  window.addEventListener('hashchange', position)
  position()

  const status = document.querySelector('.copy-status')
  let timer
  let latest = 0
  for (const button of document.querySelectorAll('.palette button')) {
    button.disabled = false
    button.addEventListener('click', async () => {
      const request = ++latest
      clearTimeout(timer)
      status.textContent = ''
      document.querySelector('.palette [data-copied]')?.removeAttribute('data-copied')
      const code = button.querySelector('code')
      const hex = code.textContent
      try {
        await navigator.clipboard.writeText(hex)
        if (request !== latest) return
        button.setAttribute('data-copied', '')
        status.textContent = 'Copied ' + hex
      } catch {
        if (request !== latest) return
        const range = document.createRange()
        range.selectNodeContents(code)
        const selection = window.getSelection()
        selection.removeAllRanges()
        selection.addRange(range)
        status.textContent = 'Select Copy to save ' + hex
      }
      timer = setTimeout(() => {
        button.removeAttribute('data-copied')
        status.textContent = ''
      }, 4000)
    })
  }
})()
