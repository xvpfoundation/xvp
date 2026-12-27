import assert from 'node:assert/strict'
import { test } from 'node:test'
import { askGitHub, faces } from './contributors.mjs'

test('contributors are the people that GitHub names, without bots', async (t) => {
  t.mock.method(globalThis, 'fetch', async () =>
    Response.json([
      { login: 'ada', id: 1, type: 'User' },
      { login: 'robot[bot]', id: 2, type: 'Bot' },
      { login: '"><script>', id: 3, type: 'User' },
      { login: 'bo-b', id: 4, type: 'User' },
    ]),
  )
  const people = await askGitHub()
  assert.deepEqual(people, [
    { login: 'ada', id: 1 },
    { login: 'bo-b', id: 4 },
  ])
  assert.match(faces(people), /href="https:\/\/github\.com\/bo-b"><img src="\/people\/4"/)
})

test('an answer that is not a list is an error', async (t) => {
  t.mock.method(globalThis, 'fetch', async () => new Response('busy', { status: 403 }))
  await assert.rejects(askGitHub(), /403/)
})

test('a list that GitHub cuts into pages is read to its end', async (t) => {
  const next = 'https://api.github.com/repositories/1/contributors?per_page=100&page=2'
  t.mock.method(globalThis, 'fetch', async (address) => {
    if (address === next) return Response.json([{ login: 'bo-b', id: 4, type: 'User' }])
    const link = `<${next}>; rel="next", <${next}>; rel="last"`
    return Response.json([{ login: 'ada', id: 1, type: 'User' }], { headers: { Link: link } })
  })
  assert.deepEqual(
    (await askGitHub()).map(({ login }) => login),
    ['ada', 'bo-b'],
  )
})

test('many visitors with an old list cost one question to GitHub', async (t) => {
  const { default: worker } = await import('./worker.js')
  let saved = Response.json({ people: [{ login: 'ada', id: 1 }], time: 0 })
  globalThis.caches = {
    default: {
      match: async () => saved.clone(),
      put: async (_, response) => (saved = response),
    },
  }
  t.after(() => delete globalThis.caches)
  const github = t.mock.method(globalThis, 'fetch', async () =>
    Response.json([{ login: 'bo-b', id: 4, type: 'User' }]),
  )
  const later = []
  const visit = () =>
    worker.fetch(
      new Request('https://example.com/people/9'),
      {},
      { waitUntil: (p) => later.push(p) },
    )
  await Promise.all(Array.from({ length: 20 }, visit))
  await Promise.all(later)
  assert.equal(github.mock.callCount(), 1)
  assert.equal((await saved.clone().json()).people[0].login, 'bo-b')
})
