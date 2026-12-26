import assert from 'node:assert/strict'
import test from 'node:test'
import { Choices } from '../src/choices.ts'

const video = (index, label, bandwidth) => ({ kind: 'video', index, label, bandwidth })
const audio = (index, language, description = false) => ({
  kind: 'audio',
  index,
  label: language,
  language,
  description,
  bandwidth: 128_000,
})

test('a choice is found again by what it is', () => {
  const choices = new Choices()
  choices.offer([video(0, '360p', 400_000), audio(0, 'en'), audio(1, 'de'), audio(2, 'de', true)])
  choices.choose('audio', 1)
  assert.equal(choices.find('audio', [audio(0, 'de', true), audio(1, 'fr'), audio(2, 'de')]), 2)
  assert.equal(choices.find('audio', [audio(0, 'en')]), undefined)
  assert.equal(choices.find('video', [video(0, '360p', 400_000)]), undefined)
  const voice = { ...audio(0, 'de'), machineGenerated: true }
  assert.equal(choices.find('audio', [voice, audio(1, 'de')]), 1)
  // Of two with the same name, the closest.
  choices.choose('video', 0)
  const list = [video(0, '720p', 4e5), video(1, '360p', 9e5), video(2, '360p', 5e5)]
  assert.equal(choices.find('video', list), 2)
  choices.choose('video', null)
  assert.equal(choices.find('video', list), undefined)
  assert.throws(() => choices.choose('video', 7), RangeError)
})

test('the list stays while a new connection has none', () => {
  const choices = new Choices()
  assert.deepEqual(choices.offer([]), [])
  choices.offer([audio(0, 'en'), audio(1, 'de')])
  choices.choose('audio', 1)
  assert.deepEqual(
    choices.offer([]).map(({ language, pinned }) => [language, pinned]),
    [
      ['en', false],
      ['de', true],
    ],
  )
})
