import { writeFileSync } from 'node:fs'
import { out } from './lib/out.mjs'

const site = 'https://xvpfoundation.com'
const name = 'XVP Foundation'
const url = (slug) => site + '/' + (slug ? slug + '/' : '')
/** The card of a page. Pages of the reference share the one of their guide. */
export const socialPath = (slug) => '/social/' + (slug.replaceAll('/', '-') || 'home') + '.jpg'
const escape = (value) =>
  value
    .replaceAll('&', '&amp;')
    .replaceAll('"', '&quot;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')

export function discoveryFiles(pages, errors) {
  const slugs = Object.keys(pages)
    .filter((slug) => !Object.hasOwn(errors, slug) && pages[slug].indexed !== false)
    .sort()
  writeFileSync(
    `${out}/robots.txt`,
    `User-agent: *
Allow: /

Sitemap: ${site}/sitemap.xml
`,
  )
  writeFileSync(
    `${out}/sitemap.xml`,
    `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${slugs.map((slug) => '  <url><loc>' + escape(url(slug)) + '</loc></url>').join('\n')}
</urlset>
`,
  )
  const groups = new Map([
    ['Players and platforms', []],
    ['Benchmarks', []],
    ['SDK documentation', []],
    ['Articles', []],
    ['Foundation', []],
  ])
  for (const slug of slugs) {
    // The first page of a reference leads to the rest.
    if (/\/reference\/[^/]+\//.test(slug)) continue
    const group =
      {
        docs: 'SDK documentation',
        articles: 'Articles',
        about: 'Foundation',
        guide: 'Foundation',
        news: 'Foundation',
        sponsors: 'Foundation',
        contributors: 'Foundation',
        benchmarks: 'Benchmarks',
      }[slug.split('/')[0]] ?? 'Players and platforms'
    const { title, description } = pages[slug]
    groups.get(group).push(`- [${title.split(' · ')[0]}](${url(slug)}): ${description}`)
  }
  groups.get('Foundation').push('- [XVP Foundation on GitHub](https://github.com/xvpfoundation)')
  writeFileSync(
    `${out}/llms.txt`,
    `# XVP Foundation

> XVP is an open source video engine written in Rust, with players and SDKs for the web, iOS, macOS, tvOS and Android. Windows and Linux are next on the roadmap.

Each platform has a page with its requirements, features and measured results. The features page compares all platforms. The Get XVP page has the players and the install line of each SDK.

${[...groups].map(([heading, items]) => '## ' + heading + '\n\n' + items.join('\n')).join('\n\n')}
`,
  )
}

export function metadata(slug, pages, profiles) {
  const { title, description } = pages[slug]
  const article = /^(articles|news)\/./.test(slug)
  const canonical = url(slug),
    image = site + socialPath(pages[slug].social ?? slug)
  const organization = { '@id': site + '/#organization' }
  const website = { '@id': site + '/#website' }
  const page = {
    '@type': slug.startsWith('news/')
      ? 'NewsArticle'
      : article || slug.startsWith('docs/')
        ? 'TechArticle'
        : slug === 'about'
          ? 'AboutPage'
          : 'WebPage',
    url: canonical,
    headline: title,
    name: title,
    description,
    image,
    inLanguage: 'en',
    isPartOf: website,
    publisher: organization,
  }
  const graph = [page]
  if (!slug) {
    graph.push(
      {
        ...organization,
        '@type': 'Organization',
        name,
        url: url(''),
        logo: site + '/guide/png/app.png',
        sameAs: profiles,
      },
      { ...website, '@type': 'WebSite', name, url: url(''), publisher: organization },
    )
  } else {
    const items = [
      '',
      ...slug.split('/').map((_, i) =>
        slug
          .split('/')
          .slice(0, i + 1)
          .join('/'),
      ),
    ].filter((key) => !key || pages[key])
    graph.push({
      '@type': 'BreadcrumbList',
      itemListElement: items.map((key, i) => ({
        '@type': 'ListItem',
        position: i + 1,
        name: key ? (pages[key].breadcrumb ?? pages[key].title) : 'Home',
        item: url(key),
      })),
    })
  }
  if (article) page.author = { ...organization, '@type': 'Organization', name, url: url('') }
  const socialTitle = title + ' · ' + name
  const alt = `${title.split(' · ')[0]}, with the XVP logo`
  const og = {
    type: article ? 'article' : 'website',
    site_name: name,
    title: socialTitle,
    description,
    url: canonical,
    image,
    'image:type': 'image/jpeg',
    'image:width': 1200,
    'image:height': 630,
    'image:alt': alt,
  }
  const twitter = {
    card: 'summary_large_image',
    site: '@xvpfoundation',
    title: socialTitle,
    description,
    image,
    'image:alt': alt,
  }
  const tags = (key, prefix, values) =>
    Object.entries(values).map(
      ([field, value]) => `<meta ${key}="${prefix}:${field}" content="${escape(String(value))}">`,
    )
  return [
    `<link rel="canonical" href="${canonical}">`,
    ...(pages.news
      ? [
          `<link rel="alternate" type="application/atom+xml" title="${name} news" href="/news/feed.xml">`,
        ]
      : []),
    `<meta name="robots" content="${pages[slug].indexed === false ? 'noindex' : 'max-image-preview:large'}">`,
    ...tags('property', 'og', og),
    ...tags('name', 'twitter', twitter),
    `<script type="application/ld+json">${JSON.stringify({ '@context': 'https://schema.org', '@graph': graph }).replaceAll('<', '\\u003c')}</script>`,
  ].join('\n  ')
}
