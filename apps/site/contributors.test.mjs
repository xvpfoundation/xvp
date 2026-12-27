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
