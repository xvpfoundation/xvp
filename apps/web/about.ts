/** The About dialog, with the details that a bug report needs. */
export function setupAbout(version: string, decoder: () => string) {
  const dialog = document.querySelector<HTMLDialogElement>('#about')!
  const element = (id: string) => dialog.querySelector<HTMLElement>('#about-' + id)!
  // The decoders and outputs of the platform that this browser offers.
  const engine = [
    'Rust · WebAssembly',
    typeof VideoDecoder !== 'undefined' && 'WebCodecs',
    ('MediaSource' in window || 'ManagedMediaSource' in window) && 'Media Source',
  ]
  element('version').textContent = version
  element('engine').textContent = engine.filter(Boolean).join(' · ')
  element('browser').textContent = browserName()

  const copy = element('copy')
  const label = copy.querySelector('span')!
  let feedback: number | undefined
  copy.onclick = async () => {
    const report = [
      'XVP ' + version,
      element('engine').textContent,
      'Playing with: ' + element('decoder').textContent,
      navigator.userAgent,
    ].join('\n')
    try {
      await navigator.clipboard.writeText(report)
      label.textContent = 'Copied'
    } catch {
      label.textContent = 'Copy failed'
    }
    clearTimeout(feedback)
    feedback = window.setTimeout(() => (label.textContent = 'Copy details'), 1800)
  }
  // A press on the backdrop reaches the dialog itself.
  dialog.onclick = (event) => {
    if (event.target === dialog) dialog.close()
  }
  document.getElementById('about-open')!.onclick = () => {
    const row = element('decoder')
    row.textContent = decoder()
    row.parentElement!.hidden = !row.textContent
    dialog.showModal()
  }
}

type Brand = { brand: string; version: string }

function browserName() {
  const data = (navigator as Navigator & { userAgentData?: { brands: Brand[] } }).userAgentData
  // A made-up brand is always in the list, and Chromium is the last resort.
  const real = data?.brands.filter((entry) => !/not.*brand/i.test(entry.brand)) ?? []
  const brand = real.find((entry) => entry.brand !== 'Chromium') ?? real[0]
  if (brand) return brand.brand + ' ' + brand.version
  const [, name, release] =
    /(Firefox|FxiOS|CriOS|EdgiOS)\/(\d+)/.exec(navigator.userAgent) ??
    /(Version)\/([\d.]+).* Safari/.exec(navigator.userAgent) ??
    []
  if (!name) return navigator.platform
  const known = { Version: 'Safari', CriOS: 'Chrome', FxiOS: 'Firefox', EdgiOS: 'Edge' }
  return (known[name as 'Version'] ?? name) + ' ' + release
}
