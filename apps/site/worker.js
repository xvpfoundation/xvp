import builtContributors from './.cache/contributors.js'
import filmSizes from './.cache/film-size.js'
import errorPage from './.cache/server-error.js'
import { askGitHub, faces } from './contributors.mjs'

function serverError(request) {
  return new Response(request.method === 'HEAD' ? null : errorPage, {
    status: 500,
    headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
  })
}

/** One address has two answers, so a cache keeps them apart. */
function varied(response) {
  const headers = new Headers(response.headers)
  headers.append('Vary', 'Accept')
  return new Response(response.body, { status: response.status, headers })
}

const kept = 'https://xvpfoundation.com/people/list'
const fresh = 10 * 60 * 1000
let asked = 0

/** The contributors of today. GitHub is asked every ten minutes, and nobody waits for that. */
async function contributors(env, ctx) {
  const saved = (await (await caches.default.match(kept))?.json()) ?? {
    people: builtContributors,
    time: 0,
  }
  const ask = async () => {
    const people = await askGitHub(env.GITHUB_TOKEN).catch((error) => {
      console.warn('Contributors: ' + error.message)
      return saved.people
    })
    await caches.default.put(
      kept,
      Response.json(
        { people, time: Date.now() },
        { headers: { 'Cache-Control': 'max-age=2592000' } },
      ),
    )
  }
  // Many visitors can find the same old list. Only the first of them asks.
  if (Date.now() - Math.max(saved.time, asked) > fresh) {
    asked = Date.now()
    ctx.waitUntil(ask())
  }
  return saved.people
}

/** The picture of a contributor, and of nobody else on GitHub. */
async function face(id, env, ctx) {
  const known = (await contributors(env, ctx)).some((person) => String(person.id) === id)
  if (!known) return new Response(null, { status: 404 })
  const picture = await fetch(`https://avatars.githubusercontent.com/u/${id}?v=4&s=160`, {
    cf: { cacheEverything: true, cacheTtl: 86400 },
  })
  const type = picture.headers.get('Content-Type') ?? ''
  if (!picture.ok || !/^image\/(png|jpeg|gif|webp)$/.test(type))
    return new Response(null, { status: 502, headers: { 'Cache-Control': 'no-store' } })
  return new Response(picture.body, {
    headers: { 'Content-Type': type, 'Cache-Control': 'public, max-age=86400' },
  })
}

/** Whether somebody asks for Markdown before HTML, as coding agents do and no browser does. */
function wantsMarkdown(accept) {
  const weight = (type) => {
    const [name, ...rest] =
      accept
        .toLowerCase()
        .split(',')
        .map((entry) => entry.trim().split(/\s*;\s*/))
        .find(([one]) => one === type) ?? []
    return name ? Number(rest.find((part) => part.startsWith('q='))?.slice(2) ?? 1) : 0
  }
  const markdown = weight('text/markdown')
  return markdown > 0 && markdown >= weight('text/html')
}

export default {
  async fetch(request, env, ctx) {
    const path = new URL(request.url).pathname
    const readable = request.method === 'GET' || request.method === 'HEAD'
    if (readable && (path === '/500' || path === '/500/')) return serverError(request)
    if (readable && path.startsWith('/people/')) return face(path.slice(8), env, ctx)
    const pageRequest = readable && path.endsWith('/')
    const withPeople = pageRequest && path === '/about/'
    // The list changes while the file stays the same, so the file cannot answer "not modified".
    if (withPeople) {
      request = new Request(request)
      request.headers.delete('If-None-Match')
      request.headers.delete('If-Modified-Since')
    }
    let response
    try {
      if (pageRequest && wantsMarkdown(request.headers.get('Accept') ?? '')) {
        const markdown = await env.ASSETS.fetch(
          new Request(new URL('index.md', request.url), request),
        )
        // A page without Markdown, or one that moved, answers as always.
        if (markdown.ok || markdown.status === 304) return varied(markdown)
      }
      response = await env.ASSETS.fetch(request)
    } catch (error) {
      if (!pageRequest) throw error
      console.error('Page asset request failed', error)
      return serverError(request)
    }
    if (pageRequest && response.status === 500) return serverError(request)
    if (withPeople && response.ok) {
      const page = varied(response)
      page.headers.delete('ETag')
      return new HTMLRewriter()
        .on('[data-contributors]', {
          async element(list) {
            list.setInnerContent(faces(await contributors(env, ctx)), { html: true })
          },
        })
        .transform(page)
    }
    if (pageRequest) return varied(response)

    const range = request.headers.get('Range')
    if (!range || request.method !== 'GET' || !filmSizes[path]) return response

    // A browser filling holes in a cached film needs the same strong tag.
    // An asset backend can honor Range but ignore If-Range.
    const version = request.headers.get('If-Range')
    if (
      version !== null &&
      (!version.startsWith('"') || version !== response.headers.get('ETag'))
    ) {
      if (response.status !== 206) return response
      await response.body?.cancel()
      const whole = new Request(request)
      whole.headers.delete('Range')
      whole.headers.delete('If-Range')
      return env.ASSETS.fetch(whole)
    }

    // Some static asset backends ignore Range. Browsers need partial responses
    // to seek in the short film before it has fully buffered.
    if (response.status !== 200) return response

    const match = /^bytes=(\d*)-(\d*)$/.exec(range)
    const size = Number(response.headers.get('Content-Length')) || filmSizes[path]
    if (!size || !match || (!match[1] && !match[2])) return response
    const start = match[1] ? Number(match[1]) : Math.max(0, size - Number(match[2]))
    const end = match[1] && match[2] ? Math.min(size - 1, Number(match[2])) : size - 1
    if (start > end) {
      return new Response(null, { status: 416, headers: { 'Content-Range': 'bytes */' + size } })
    }

    const headers = new Headers(response.headers)
    headers.set('Accept-Ranges', 'bytes')
    headers.set('Content-Range', `bytes ${start}-${end}/${size}`)
    // Stream the common initial request. Only slice the bounded preview for seeks.
    const body =
      start === 0 && end === size - 1
        ? response.body
        : (await response.blob()).slice(start, end + 1)
    return new Response(body, { status: 206, headers })
  },
}
