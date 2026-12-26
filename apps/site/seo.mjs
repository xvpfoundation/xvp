import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { parse } from './lib/markdown.mjs'
import { out } from './lib/out.mjs'
import { hasMarkdown } from './lib/plain.mjs'
import { site } from './lib/site.mjs'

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
    ['SDK documentation', []],
    ['Players and platforms', []],
    ['Benchmarks', []],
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
    groups
      .get(group)
      .push(
        `- [${title.split(' · ')[0]}](${url(slug)}${hasMarkdown(slug) ? 'index.md' : ''}): ${description}`,
      )
  }
  groups.get('Foundation').push('- [XVP Foundation on GitHub](https://github.com/xvpfoundation)')
  writeFileSync(
    `${out}/llms.txt`,
    `# XVP Foundation

> XVP is an open source video engine written in Rust, with players and SDKs for the web, iOS, macOS, tvOS and Android. Windows and Linux are next on the roadmap.

To build with an SDK, read the guide of its platform, and then its reference, where every public name has a page. The web SDK is on npm as xvp-web, the Android SDK on Maven Central as com.xvpfoundation.xvp, and all of the SDKs are on GitHub.

Links that end in \`index.md\` lead to Markdown. The same pages answer in Markdown to a request with \`Accept: text/markdown\`. A skill for coding agents is at ${site}${skills}xvp/SKILL.md

${[...groups].map(([heading, items]) => '## ' + heading + '\n\n' + items.join('\n')).join('\n\n')}
`,
  )
}

const skills = '/.well-known/agent-skills/'

/** The skill of the repository, where agents look for one: agentskills.io, discovery 0.2.0. */
export function skillFiles() {
  const file = readFileSync('../../skills/xvp/SKILL.md')
  const { name: skill, description } = parse(file.toString(), 'the skill').data
  const path = `${skills}${skill}/SKILL.md`
  mkdirSync(`${out}${skills}${skill}`, { recursive: true })
  writeFileSync(out + path, file)
  const digest = 'sha256:' + createHash('sha256').update(file).digest('hex')
  writeFileSync(
    `${out}${skills}index.json`,
    JSON.stringify({
      $schema: 'https://schemas.agentskills.io/discovery/0.2.0/schema.json',
      skills: [{ name: skill, type: 'skill-md', description, url: path, digest }],
    }),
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
  if (pages[slug].date) page.datePublished = pages[slug].date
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
    ...(hasMarkdown(slug)
      ? ['<link rel="alternate" type="text/markdown" title="Markdown" href="index.md">']
      : []),
    `<meta name="robots" content="${pages[slug].indexed === false ? 'noindex' : 'max-image-preview:large'}">`,
    ...tags('property', 'og', og),
    ...tags('name', 'twitter', twitter),
    `<script type="application/ld+json">${JSON.stringify({ '@context': 'https://schema.org', '@graph': graph }).replaceAll('<', '\\u003c')}</script>`,
  ].join('\n  ')
}
