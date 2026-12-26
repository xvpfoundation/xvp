import filmSizes from './.cache/film-size.js'
import errorPage from './.cache/server-error.js'

function serverError(request) {
  return new Response(request.method === 'HEAD' ? null : errorPage, {
    status: 500,
    headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
  })
}

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname
    const readable = request.method === 'GET' || request.method === 'HEAD'
    if (readable && (path === '/500' || path === '/500/')) return serverError(request)
    const pageRequest = readable && path.endsWith('/')
    let response
    try {
      response = await env.ASSETS.fetch(request)
    } catch (error) {
      if (!pageRequest) throw error
      console.error('Page asset request failed', error)
      return serverError(request)
    }
    if (pageRequest && response.status === 500) return serverError(request)

    // Some static asset backends ignore Range. Browsers need partial responses
    // to seek in the short film before it has fully buffered.
    const range = request.headers.get('Range')
    if (!range || request.method !== 'GET' || response.status !== 200 || !filmSizes[path])
      return response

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
