// The frame around every page: head, header and footer.
import { escape } from './ui.mjs'

export const github = 'https://github.com/xvpfoundation/xvp'

const nav = [
  ['platforms', 'Platforms'],
  ['platforms/features', 'Features'],
  ['benchmarks', 'Benchmarks'],
  ['docs', 'Docs'],
  ['news', 'News'],
  ['about', 'Foundation'],
]
const map = [
  [
    'Platforms',
    ['web', 'ios', 'macos', 'tvos', 'android', 'windows', 'linux'].map((id) => 'platforms/' + id),
  ],
  ['XVP', ['downloads', 'platforms/features', 'formats', 'benchmarks', 'platforms/roadmap']],
  ['Developers', ['docs', 'docs/web', 'docs/apple', 'docs/android', 'docs/agents']],
  ['Foundation', ['about', 'news', 'articles', 'sponsors', 'contributors', 'guide']],
]
const names = { downloads: 'Get XVP', docs: 'Getting started', about: 'About', guide: 'Brand' }

const logo = `<svg viewBox="0 0 332 100" role="img" aria-label="XVP"><path class="flow" d="M6 4C29 4 50 17 60 39C70 17 91 4 114 4V36Q87 36 77 50Q87 64 114 64V96C91 96 70 83 60 61C50 83 29 96 6 96V64Q33 64 43 50Q33 36 6 36Z"/><path transform="translate(146 22.4) scale(.92)" fill="none" stroke="currentColor" stroke-width="14" stroke-linecap="round" stroke-linejoin="round" d="M7 6 48 54 M48 6 7 54 M71 6 92 52Q94 56 96 52L117 6 M142 54V6H174A15 15 0 0 1 174 36H142"/></svg>`

const route = (slug) => (slug ? `/${slug}/` : '/')
const label = (page) => page.breadcrumb ?? page.title

// Pages whose address does not say which section they belong to.
const homes = {
  sponsors: 'about',
  contributors: 'about',
  guide: 'about',
  articles: 'news',
  formats: 'platforms/features',
}

/** Where the page sits: an exact match, or the deepest section that contains it. */
function current(slug) {
  const place = homes[slug.split('/')[0]] ?? slug
  const [match] = nav
    .map(([key]) => key)
    .filter((key) => place === key || place.startsWith(key + '/'))
    .toSorted((a, b) => b.length - a.length)
  return match
}

/** Links leave out pages that do not exist, so the frame never points at nothing. */
export function render({ slug, page, pages, head = '' }) {
  const { title, description, body, styles = [], scripts = [], className = '' } = page
  const here = current(slug)
  const links = nav
    .filter(([key]) => pages[key])
    .map(
      ([key, name]) =>
        `<li><a href="${route(key)}"${key === here ? ` aria-current="${key === slug ? 'page' : 'true'}"` : ''}>${name}${key === here ? '<i class="here"></i>' : ''}</a></li>`,
    )
    .join('')
  const footer = map
    .map(
      ([heading, slugs]) =>
        `<div><h2>${heading}</h2><ul>${slugs
          .filter((key) => pages[key])
          .map((key) => `<li><a href="${route(key)}">${names[key] ?? label(pages[key])}</a></li>`)
          .join('')}</ul></div>`,
    )
    .join('')
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>${slug ? escape(title) + ' · XVP Foundation' : escape(title)}</title>
<meta name="description" content="${escape(description)}">
<meta name="color-scheme" content="light dark">
<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#0b0b0e" media="(prefers-color-scheme: dark)">
<link rel="icon" href="/guide/svg/favicon.svg">
<link rel="preload" href="/fonts/mona-sans.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="/site.css">
<link rel="expect" href="#main" blocking="render">
${styles.map((file) => `<link rel="stylesheet" href="${file}">`).join('\n')}
${head}
<script type="module" src="/site.js"></script>
${scripts.map((file) => `<script type="module" src="${file}"></script>`).join('\n')}
</head>
<body id="top"${className ? ` class="${className}"` : ''}>
<a class="skip" href="#main">Skip to content</a>
<header class="site-header"><div class="wrap">
<a class="site-logo" href="/" aria-label="XVP Foundation home">${logo}</a>
<nav class="site-nav site-menu" id="site-menu" popover aria-label="Main"><ul>${links}</ul></nav>
${pages.downloads ? `<a class="button small" href="/downloads/">Get XVP</a>` : ''}
<button type="button" class="menu-button" popovertarget="site-menu" aria-label="Menu"><svg viewBox="0 0 22 22" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M2 7H20"/><path d="M2 15H20"/></svg></button>
</div></header>
<main id="main" tabindex="-1">
${body}
</main>
<footer class="site-footer"><div class="wrap">
<nav class="footer-map" aria-label="Footer">${footer}</nav>
<div class="footer-end"><p>XVP is free and open source under the MIT license.</p>
<ul>
<li><a href="${github}">GitHub</a></li>
<li><a href="https://x.com/xvpfoundation">X</a></li>
<li><a href="https://www.linkedin.com/company/xvpfoundation/">LinkedIn</a></li>
<li><a href="mailto:hello@xvpfoundation.com">Email</a></li>
</ul></div>
</div></footer>
</body>
</html>`
}
