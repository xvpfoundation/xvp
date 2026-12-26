import { readdirSync } from 'node:fs'

/** Every page of the site by its address. */
export const pages = {}

// Every module in pages/ exports its pages by address. SITE_PAGES names the
// modules to load, so one that is being worked on cannot stop another build.
const only = process.env.SITE_PAGES?.split(',')
for (const file of readdirSync(new URL('pages/', import.meta.url)).sort())
  if (file.endsWith('.mjs') && (!only || only.includes(file.replace('.mjs', ''))))
    Object.assign(pages, (await import('./pages/' + file)).default)

/** The pages that the server shows when it cannot show another. */
export const errors = Object.fromEntries(
  ['404', '500'].filter((slug) => pages[slug]).map((slug) => [slug, pages[slug]]),
)
