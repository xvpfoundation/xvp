import assert from 'node:assert/strict'
import { test } from 'node:test'
import { askGitHub, faces, readContributors } from './contributors.mjs'

/** GitHub with these contributors, and these authors of the latest commits. */
const github = (contributors, authors) => async (address) =>
  Response.json(
    address.includes('/commits?') ? authors.map((author) => ({ author })) : contributors,
  )

test('contributors are the people that GitHub names, without bots', async (t) => {
  t.mock.method(
    globalThis,
    'fetch',
    github(
      [
        { login: 'ada', id: 1, type: 'User' },
        { login: 'robot[bot]', id: 2, type: 'Bot' },
        { login: '"><script>', id: 3, type: 'User' },
        { login: 'bo-b', id: 4, type: 'User' },
      ],
      [],
    ),
  )
  const people = await askGitHub()
  assert.deepEqual(people, [
    { login: 'ada', id: 1 },
    { login: 'bo-b', id: 4 },
  ])
  assert.match(faces(people), /href="https:\/\/github\.com\/bo-b"><img src="\/people\/4"/)
})

test('the author of a new commit is there before GitHub counts it', async (t) => {
  const ada = { login: 'ada', id: 1, type: 'User' }
  const jay = { login: 'jay', id: 5, type: 'User' }
  // GitHub names no author when it does not know the address of a commit.
  t.mock.method(globalThis, 'fetch', github([ada], [jay, null, ada, jay]))
  assert.deepEqual(await askGitHub(), [
    { login: 'ada', id: 1 },
    { login: 'jay', id: 5 },
  ])
})

test('an answer that is not a list is an error', async (t) => {
  t.mock.method(globalThis, 'fetch', async () => new Response('busy', { status: 403 }))
  await assert.rejects(askGitHub(), /403/)
})

test('a list that GitHub cuts into pages is read to its end', async (t) => {
  const next = 'https://api.github.com/repositories/1/contributors?per_page=100&page=2'
  t.mock.method(globalThis, 'fetch', async (address) => {
    if (address.includes('/commits?')) return Response.json([])
    if (address === next) return Response.json([{ login: 'bo-b', id: 4, type: 'User' }])
    const link = `<${next}>; rel="next", <${next}>; rel="last"`
    return Response.json([{ login: 'ada', id: 1, type: 'User' }], { headers: { Link: link } })
  })
  assert.deepEqual(
    (await askGitHub()).map(({ login }) => login),
    ['ada', 'bo-b'],
  )
})

test('a build that GitHub refuses keeps the people of the live site', async (t) => {
  const people = [
    { login: 'ada', id: 1 },
    { login: 'bo-b', id: 4 },
  ]
  t.mock.method(console, 'warn', () => {})
  t.mock.method(globalThis, 'fetch', async (address) =>
    address.startsWith('https://api.github.com/')
      ? new Response('busy', { status: 403 })
      : new Response(`<a href="https://github.com/xvpfoundation">Us</a>${faces(people)}`),
  )
  assert.deepEqual(await readContributors(), people)
})

test('a build without any contributors stops', async (t) => {
  t.mock.method(console, 'warn', () => {})
  const answers = [
    [new Response('busy', { status: 503 }), /503/],
    [new Response('<ul></ul>'), /No contributors/],
  ]
  for (const [live, reason] of answers) {
    t.mock.method(globalThis, 'fetch', async (address) =>
      address.startsWith('https://api.github.com/') ? new Response('', { status: 403 }) : live,
    )
    await assert.rejects(readContributors(), reason)
  }
})
