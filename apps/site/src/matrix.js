// Filters for the feature matrix and the roadmap, and the search on the formats
// page. All three pages are complete without this file. Here it only hides rows,
// says limits in words, and keeps the address in step so that a view can be shared.
const plain = (text) =>
  text
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
/** Whether a word of the text starts with the term: "airplay" is not a part of "FairPlay". */
const starts = (text, term) => {
  const words = (one) => ' ' + one.replace(/[^\p{L}\p{N}+]+/gu, ' ').trim()
  return !term.trim() || words(text).includes(words(term))
}
const statuses = { yes: 'works', some: 'limited', planned: 'planned', unchecked: 'unchecked' }

const root = document.querySelector('[data-matrix], [data-gaps]')
if (root) {
  const gaps = 'gaps' in root.dataset
  const body = root.querySelector('.indexed-body') ?? root
  const form = body.querySelector('form')
  const bar = body.querySelector('.bar')
  const areas = [...body.querySelectorAll('.area')]
  const found = body.querySelector('[role=status]')
  const names = Object.fromEntries(
    [...form.elements.platform]
      .filter((one) => one.value)
      .map((one) => [one.value, one.parentElement.textContent]),
  )

  const rows = areas.flatMap((area) =>
    [...area.querySelectorAll('[data-row]')].map((element) => {
      const details = element.querySelector('details')
      const name = element.querySelector('summary, .name') ?? element.querySelector('th')
      const reasons = {}
      for (const group of element.querySelectorAll('[data-for]'))
        for (const id of group.dataset.for.split(' '))
          reasons[id] = group.querySelector('dd').textContent
      const cells = Object.fromEntries(
        [...element.querySelectorAll('[data-on]')].map((cell) => [cell.dataset.on, cell]),
      )
      return {
        element,
        area,
        details,
        name,
        cells,
        reasons,
        text: plain(
          [
            name.textContent,
            element.dataset.also,
            area.querySelector('h3, summary > .name').textContent,
          ].join(' '),
        ),
        label: plain(name.textContent),
      }
    }),
  )

  // With one platform chosen, the row says its limit, so there is nothing to open.
  function tell(row, only) {
    if (gaps) return
    for (const [id, cell] of Object.entries(row.cells)) {
      cell.querySelector('.why')?.remove()
      cell.colSpan = id === only ? 5 : 1
      if (id !== only || !row.reasons[id]) continue
      const why = document.createElement('span')
      why.className = 'why'
      why.textContent = row.reasons[id]
      cell.firstElementChild.append(why)
    }
    if (!row.details) return
    row.plain ??= Object.assign(document.createElement('span'), {
      className: 'plain',
      textContent: row.name.textContent,
    })
    row.details.hidden = Boolean(only)
    if (only) row.details.after(row.plain)
    else row.plain.remove()
  }

  let last = { platform: '', status: '', q: '' }
  const chosen = () => {
    const data = new FormData(form)
    return {
      platform: data.get('platform') ?? '',
      status: data.get('status') ?? '',
      q: data.get('q').trim(),
    }
  }

  function summary({ platform, status, q }, count) {
    const noun = `feature${count === 1 ? '' : 's'}`
    const one = names[platform] === 'Web' ? 'the web' : names[platform]
    const state = gaps
      ? ' planned'
      : ({
          yes: count === 1 ? ' that works' : ' that work',
          some: ' with limits',
          planned: ' still planned',
          unchecked: ' not checked',
        }[status] ?? '')
    const where = platform ? ` ${gaps ? 'for' : 'on'} ${one}` : ''
    return `${count} ${noun}${state}${where}${q ? ` matching “${q}”` : ''}`
  }

  function apply(view) {
    const { platform, status, q } = view
    // Words that stand together in a name are looked for together: "picture in picture".
    const phrase = plain(q).trim()
    const terms = rows.some((row) => starts(row.text, phrase))
      ? [phrase].filter(Boolean)
      : phrase.split(/\s+/)
    const active = Boolean(platform || status || q)
    const ranges = []
    const counts = new Map(areas.map((area) => [area, 0]))
    const sizes = {}
    let total = 0
    if (platform) body.dataset.only = platform
    else delete body.dataset.only

    for (const row of rows) {
      const states = Object.entries(row.cells)
        .filter(([id]) => !platform || id === platform)
        .map(([, cell]) => cell.dataset.state)
      const reasons = plain(
        platform ? (row.reasons[platform] ?? '') : Object.values(row.reasons).join(' '),
      )
      const fits =
        (gaps ? states.includes('planned') : !status || states.includes(statuses[status])) &&
        terms.every((term) => starts(row.text, term) || starts(reasons, term))
      row.element.hidden = !fits
      if (platform !== last.platform) tell(row, platform)
      if (row.details && !platform) {
        // A match that is only in the limit opens the row. Clearing closes it again.
        const inside = fits && terms.some((term) => !starts(row.text, term))
        if (inside && !row.details.open) row.details.open = row.opened = true
        else if (!inside && row.opened) row.details.open = row.opened = false
      }
      if (!fits) continue
      total++
      counts.set(row.area, counts.get(row.area) + 1)
      if (gaps)
        for (const id of Object.keys(row.cells))
          for (const key of [row.area.id + id, id]) sizes[key] = (sizes[key] ?? 0) + 1
      if (terms.length) ranges.push(...marks(row.element, terms))
    }

    for (const [area, count] of counts) {
      area.hidden = !count
      if (area.matches('details')) {
        if (active && !area.open) area.open = area.opened = true
        else if (!active && area.opened) area.open = area.opened = false
      }
      for (const one of root.querySelectorAll(`[data-count="${area.id}"]`)) {
        one.textContent = count
        one.parentElement.classList.toggle('none', !count)
      }
    }
    for (const one of root.querySelectorAll('.areas .size')) {
      const size = sizes[(one.closest('.area')?.id ?? '') + one.dataset.size] ?? 0
      one.lastElementChild.textContent = size
      one.classList.toggle('zero', !size)
    }
    found.textContent = summary(view, total)
    for (const one of body.querySelectorAll('.clear')) one.hidden = !active
    body.querySelector('.nothing').hidden = total > 0
    if (globalThis.Highlight) CSS.highlights.set('found', new Highlight(...ranges))
    last = view
  }

  function marks(element, terms) {
    const ranges = []
    const walk = document.createTreeWalker(element, NodeFilter.SHOW_TEXT)
    for (let node; (node = walk.nextNode());) {
      if (node.parentElement.closest('.state > span:not(.why)')) continue
      const text = node.data.toLowerCase()
      for (const term of terms)
        for (let at = text.indexOf(term); at >= 0; at = text.indexOf(term, at + term.length)) {
          const range = new Range()
          range.setStart(node, at)
          range.setEnd(node, at + term.length)
          ranges.push(range)
        }
    }
    return ranges
  }

  const edge = () => bar.getBoundingClientRect().bottom
  /** Bring the first result under the bar, unless the visitor can see it already. */
  function toStart() {
    const list = areas[0].parentElement
    const gap =
      list.getBoundingClientRect().top - bar.offsetHeight - parseFloat(getComputedStyle(bar).top)
    if (gap < 0) scrollBy({ top: gap, behavior: 'instant' })
  }
  function change(jump) {
    const view = chosen()
    // Changing the platform keeps the row that the visitor was reading in its place.
    const line = edge()
    const stuck = bar.getBoundingClientRect().top <= parseFloat(getComputedStyle(bar).top) + 1
    const reading = stuck
      ? rows.find(
          ({ element }) =>
            element.getClientRects().length && element.getBoundingClientRect().bottom > line,
        )
      : null
    const before = reading?.element.getBoundingClientRect().top
    apply(view)
    if (!jump && reading?.element.getClientRects().length)
      scrollBy({ top: reading.element.getBoundingClientRect().top - before, behavior: 'instant' })
    else toStart()
    const query = new URLSearchParams(Object.entries(view).filter(([, value]) => value))
    history.replaceState(null, '', location.pathname + (query.size ? '?' + query : ''))
  }

  function restore() {
    const query = new URLSearchParams(location.search)
    form.reset()
    for (const name of ['platform', 'status']) {
      const options = form.elements[name]
      const match =
        options && [...options].find((one) => one.value === query.get(name)?.toLowerCase())
      if (match) match.checked = true
    }
    form.elements.q.value = query.get('q') ?? ''
    apply(chosen())
  }
  function land() {
    const target = location.hash ? document.getElementById(location.hash.slice(1)) : null
    if (target?.matches('details')) target.open = true
    if (target) target.scrollIntoView({ behavior: 'instant' })
    else if (location.search && Object.values(chosen()).some(Boolean))
      root.closest('.chapter').scrollIntoView({ behavior: 'instant' })
  }

  form.addEventListener('submit', (event) => event.preventDefault())
  form.addEventListener('input', (event) => change(event.target.name === 'q'))
  for (const one of body.querySelectorAll('.clear'))
    one.addEventListener('click', (event) => {
      event.preventDefault()
      form.reset()
      change(true)
      form.elements.q.focus({ preventScroll: true })
    })
  form.elements.q.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || !form.elements.q.value) return
    event.preventDefault()
    form.elements.q.value = ''
    change(true)
  })
  // Links to a view of this same page need no new page.
  document.addEventListener('click', (event) => {
    const link = event.target.closest('a[href^="?"]')
    if (!link || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    event.preventDefault()
    history.pushState(null, '', link.getAttribute('href'))
    restore()
    land()
  })
  addEventListener('popstate', () => {
    restore()
    if (location.hash) land()
  })
  if (!gaps)
    body.addEventListener('click', (event) => {
      const details = event.target.closest('tr')?.querySelector('details:not([hidden])')
      if (!details || event.target.closest('details, a') || !getSelection().isCollapsed) return
      details.open = !details.open
    })

  restore()
  if (performance.getEntriesByType('navigation')[0]?.type === 'navigate') land()

  // The index names the area under the bar.
  const links = [...root.querySelectorAll('.index a, .index-small a')]
  const spy = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries)
        for (const link of links)
          if (link.hash === '#' + target.id) {
            if (isIntersecting) link.setAttribute('aria-current', 'true')
            else link.removeAttribute('aria-current')
          }
    },
    { rootMargin: '-30% 0px -69.9% 0px' },
  )
  for (const area of areas) spy.observe(area)
  for (const link of root.querySelectorAll('.index-small a'))
    link.addEventListener('click', () => (link.closest('details').open = false))
}

// ---- Formats: one field, one answer. The tables on the page are the data. ----
const lookup = document.querySelector('[data-lookup]')
if (lookup) {
  const compact = (text) =>
    plain(text)
      .replace(/μ/g, 'u')
      .replace(/[^a-z0-9+]/g, '')
  const kinds = {
    container: ['File type', 'reads'],
    video: ['Video codec', 'decodes'],
    audio: ['Sound codec', 'decodes'],
    subtitle: ['Subtitles', 'reads'],
    stream: ['Streaming', 'plays'],
  }
  const entries = [...document.querySelectorAll('.catalog tbody tr')].map((row) => {
    const { short, also, ends, then: fallback, tier, except } = row.dataset
    const name = row.querySelector('b').textContent
    const names = [short, name, ...(also?.split('|') ?? [])].filter(Boolean)
    return {
      row,
      name,
      short: short ?? name,
      names: names.map(compact),
      words: names.flatMap((one) => plain(one).split(/[^a-z0-9+]+/)).filter(Boolean),
      ends: ends?.split(' ') ?? [],
      kind: row.closest('table').dataset.kind,
      weight: { core: 6, common: 3 }[tier] ?? 0,
      fallback,
      except: except?.split(',').map((one) => one.split(':')),
      cells: [...row.cells].slice(1, 4).map(({ dataset }) => dataset),
      tests: row.cells[4].dataset.tests?.split(';').map((one) => one.split('|')) ?? [],
      note: row.querySelector('.remark')?.textContent,
    }
  })

  function find(query) {
    const text = plain(query.trim())
    // A whole file name, or an ending such as .mkv.
    const end = text.match(/\.([a-z0-9]{1,8})$/)?.[1]
    const byEnd =
      end &&
      !/^h?\.?26[1-6]$/.test(compact(text)) &&
      entries.filter((one) => one.ends.includes(end))
    if (byEnd?.length) return byEnd.toSorted((a, b) => b.weight - a.weight)
    const short = compact(text)
    if (!short) return []
    const score = (one) => {
      const best = one.names.includes(short)
        ? 90
        : one.ends.includes(short)
          ? 85
          : one.names.some((name) => name.startsWith(short))
            ? 60
            : one.words.some((word) => word.startsWith(short))
              ? 50
              : short.length > 2 && one.names.some((name) => name.includes(short))
                ? 30
                : 0
      return best && best + one.weight + (one.tests.length ? 3 : 0)
    }
    return entries
      .map((one) => [score(one), one])
      .filter(([value]) => value)
      .toSorted(([a], [b]) => b - a)
      .map(([, one]) => one)
  }

  const node = (tag, props = {}, ...children) => {
    const made = Object.assign(document.createElement(tag), props)
    made.append(...children)
    return made
  }
  const join = (list) => list.join(', ').replace(/, ([^,]+)$/, ' and $1')
  const unique = (list) => [...new Set(list)]

  const addOn = 'FFmpeg add-on'
  function sentence(one, { state, by }, android = false) {
    if (state === 'planned') return 'Planned.'
    if (by === 'Gateway') return 'Through a gateway that your service runs.'
    const verb = kinds[one.kind][1]
    if (by === 'System or XVP') return `The system ${verb} it, or XVP does if the system cannot.`
    if (by === addOn) return `The FFmpeg add-on ${verb} it. That is one more dependency.`
    const who = (name) =>
      ({
        Browser: 'The browser',
        System: one.kind === 'video' || one.kind === 'audio' ? 'The system' : 'AVPlayer',
      })[name] ?? name
    // XVP's own decoders for Android come before all others and need nobody after them.
    const last = android ? by === 'System' && one.fallback && `the ${addOn}` : one.fallback
    const next = last && last !== by ? `, or ${last} if it fails` : ''
    return `${who(by)} ${verb} it${next}.`
  }
  function verdict(one) {
    const [web, apple, android] = one.cells.map(({ state }) => state)
    const works = one.kind === 'subtitle' ? 'Works' : 'Plays'
    const added = one.cells[2].by === addOn
    const limits = (...all) => (all.includes('limited') ? ', with limits' : '')
    if (apple === 'planned')
      return android === 'planned'
        ? `${works} on the web${limits(web)}. Planned for the other platforms.`
        : `${works} on the web and Android${limits(web, android)}. Planned for macOS, iOS and tvOS.`
    if (android === 'planned')
      return `${works} on the web, macOS, iOS and tvOS${limits(web, apple)}. Planned for Android.`
    return added
      ? `${works} on all five platforms${limits(web, apple)}. On Android, it needs the ${addOn}.`
      : `${works} on all five platforms${limits(web, apple, android)}.`
  }
  function tested(one) {
    if (!one.tests.length)
      return 'Not in our test files. XVP ships what it needs, and we have not checked it on every platform.'
    const inside =
      one.kind === 'container'
        ? one.tests.map(([, video, audio]) => `${video} with ${audio}`)
        : unique(one.tests.map(([container]) => container))
    return `${one.tests.length} of ${lookup.dataset.files} files, ${one.kind === 'container' ? 'holding' : 'in'} ${join(inside)}. Picture and sound were right ${lookup.dataset.tested}.`
  }
  function describe(one, level) {
    const facts = [
      ['Web', sentence(one, one.cells[0]), one.cells[0].state],
      ['macOS, iOS, tvOS', sentence(one, one.cells[1]), one.cells[1].state],
      ['Android', sentence(one, one.cells[2], true), one.cells[2].state],
      ['In our test', tested(one)],
    ]
    for (const [where, by] of one.except ?? [])
      facts[1][1] += ` ${where}: ${sentence(one, { state: 'works', by }).replace(/^T/, 't')}`
    if (one.note) facts.push(['Good to know', one.note])
    const ending = one.kind === 'container' && one.ends.length
    const title = ending ? '.' + one.ends[0] : one.name.includes(one.short) ? one.name : one.short
    const kind = kinds[one.kind][0]
    return [
      node(
        'p',
        { className: 'what' },
        one.name === title ? kind : `${one.name}, ${kind.toLowerCase()}`,
      ),
      node(level, { textContent: title }),
      node('p', { className: 'lead', textContent: verdict(one) }),
      node(
        'dl',
        { className: 'facts' },
        ...facts.map(([name, text, state]) =>
          node(
            'div',
            {},
            node('dt', {}, state ? node('span', { className: `state ${state}` }, name) : name),
            node('dd', { textContent: text }),
          ),
        ),
      ),
    ]
  }

  const field = lookup.elements.q
  const answer = lookup.querySelector('.answer')
  const status = lookup.querySelector('[role=status]')
  const topics = [
    [/^(drm|widevine|playready|fairplay|hdcp|eme|clear ?key|protected)/, 'Protected video', 'DRM'],
    [/^(hdr|hlg|dolby vision|tone ?map)/, 'HDR', 'HDR'],
  ]
  function show(query, choice) {
    const topic = topics.find(([test]) => test.test(plain(query.trim())))
    const list = topic ? [] : find(query)
    const one = choice ?? list[0]
    answer.hidden = !query.trim()
    if (answer.hidden) {
      answer.replaceChildren()
      status.textContent = ''
      return
    }
    if (!one) {
      const link = topic
        ? node('a', {
            className: 'go',
            href: `/platforms/features/?q=${topic[2]}`,
            textContent: 'See what works where',
          })
        : node('a', {
            className: 'go out',
            href: 'https://github.com/xvpfoundation/xvp/issues',
            textContent: 'Ask for it on GitHub',
          })
      const text = topic
        ? `${topic[1]} depends on more than a decoder. The feature list has the details for each platform.`
        : `We do not know “${query.trim()}”. Check the spelling, or look for the name of the codec.`
      answer.replaceChildren(node('p', { className: 'lead', textContent: text }), link)
      status.textContent = text
      return
    }
    const others = list.filter((other) => other !== one).slice(0, 8)
    const parts = describe(one, 'h2')
    parts.push(
      node('a', {
        className: 'go',
        href: 'https://xvp.app/',
        target: '_blank',
        rel: 'noopener',
        textContent: 'Try your own file in the web player',
      }),
    )
    if (others.length)
      parts.push(
        node(
          'p',
          { className: 'others' },
          'Also found: ',
          ...others.map((other) => {
            const button = node('button', { type: 'button', textContent: other.name })
            button.addEventListener('click', () => {
              show(query, other)
              answer.querySelector('h2').scrollIntoView({ block: 'nearest' })
            })
            return button
          }),
        ),
      )
    answer.replaceChildren(...parts)
    status.textContent = `${one.name}. ${verdict(one)}`
  }
  const remember = () => {
    const q = field.value.trim()
    history.replaceState(
      null,
      '',
      location.pathname + (q ? '?q=' + encodeURIComponent(q) : '') + location.hash,
    )
  }
  const ask = (query) => {
    field.value = query
    show(query)
  }
  field.addEventListener('input', () => {
    show(field.value)
    remember()
  })
  lookup.addEventListener('submit', (event) => event.preventDefault())
  for (const link of lookup.querySelectorAll('.tries a'))
    link.addEventListener('click', (event) => {
      if (event.metaKey || event.ctrlKey || event.shiftKey) return
      event.preventDefault()
      ask(link.textContent)
      remember()
    })
  ask(new URLSearchParams(location.search).get('q') ?? '')

  // A name on the wall shows the same answer in a card beside it.
  const card = node('div', {
    className: 'note-card card',
    popover: 'auto',
    role: 'dialog',
    tabIndex: -1,
    autofocus: true,
  })
  document.querySelector('main').append(card)
  const named = new Map(entries.map((one) => [one.row.id, one]))
  let from
  for (const link of document.querySelectorAll('.wall a')) {
    link.ariaHasPopup = 'dialog'
    link.addEventListener('click', (event) => {
      if (event.metaKey || event.ctrlKey || event.shiftKey) return
      event.preventDefault()
      const one = named.get(link.hash.slice(1))
      from?.style.removeProperty('anchor-name')
      from = link
      link.style.anchorName = '--picked'
      const row = node('a', {
        className: 'go',
        href: link.hash,
        textContent: 'Find it in the list',
      })
      row.addEventListener('click', () => {
        card.hidePopover()
        one.row.closest('details').open = true
      })
      card.replaceChildren(...describe(one, 'h2'), row)
      card.ariaLabel = one.name
      card.showPopover()
      card.scrollTop = 0
    })
  }
  // Older browsers do not open a closed part for a link that points into it.
  const reveal = () => {
    const target = location.hash && document.getElementById(location.hash.slice(1))
    const details = target && target.closest('details:not([open])')
    if (!details) return
    details.open = true
    target.scrollIntoView()
  }
  addEventListener('hashchange', reveal)
  reveal()
}
