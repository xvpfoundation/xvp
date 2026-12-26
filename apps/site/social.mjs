// Run by hand after a build: node social.mjs [route ...]. The site ships the finished
// cards, so its Cloudflare build needs neither Chrome nor a font.
import { chromium } from '@playwright/test'
import { mkdirSync, readFileSync } from 'node:fs'
import { pages } from './pages.mjs'
import { socialPath } from './seo.mjs'

// Every card is the page's title over the logo's own shape.
const flow = readFileSync('../../brand/master.svg', 'utf8').match(/id="flow"[^>]+ d="([^"]+)"/)[1]
const data = (file, type) => `data:${type};base64,${readFileSync(file).toString('base64')}`
const wanted = process.argv.slice(2)

const browser = await chromium.launch({ channel: 'chrome' })
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 } })
  const logo = readFileSync('../../brand/svg/lockup-on-dark.svg', 'utf8')
  const font = data('src/fonts/mona-sans.woff2', 'font/woff2')
  mkdirSync('src/social', { recursive: true })
  for (const [slug, { title, social, card = title.split(' · ')[0] }] of Object.entries(pages)) {
    if (social || /^\d/.test(slug) || (wanted.length && !wanted.includes(slug || 'home'))) continue
    await page.setContent(`<style>
@font-face{font-family:Mona;src:url(${font});font-weight:200 900;font-stretch:75% 125%}
body{margin:0;background:#102e2a;color:#fff;font-family:Mona;overflow:hidden}
.art{position:absolute;right:-150px;top:50%;width:900px;translate:0 -50%;fill:#1d4a43}
header svg{position:absolute;left:64px;top:56px;width:auto;height:52px}
h1{position:absolute;left:64px;right:64px;bottom:56px;margin:0;font-size:112px;font-weight:650;font-stretch:112%;line-height:.98;letter-spacing:-.045em;text-wrap:balance}
</style><svg class="art" viewBox="6 4 108 92"><path d="${flow}"/></svg><header>${logo}</header><h1>${card}</h1>`)
    await page.evaluate(() => document.fonts.ready)
    await page.locator('h1').evaluate((el) => {
      let size = 112
      while (el.offsetHeight > 2.1 * size && size > 56) el.style.fontSize = (size -= 4) + 'px'
    })
    await page.screenshot({ path: 'src' + socialPath(slug), quality: 82 })
  }
} finally {
  await browser.close()
}
