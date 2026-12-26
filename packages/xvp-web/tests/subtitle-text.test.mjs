import assert from 'node:assert/strict'
import test from 'node:test'
import { subtitleEncoding, subtitleText } from '../src/subtitle-text.ts'

test('byte order marks and valid UTF-8 win over the page language', () => {
  const text = 'سلام'
  const utf16 = new Uint8Array([
    0xff,
    0xfe,
    ...new Uint8Array(new Uint16Array([...text].map((c) => c.charCodeAt(0))).buffer),
  ])
  assert.equal(subtitleEncoding(utf16, 'ru'), 'utf-16le')
  assert.equal(subtitleText(utf16, undefined, 'ru'), text)
  assert.equal(subtitleText(new TextEncoder().encode(text), undefined, 'ru'), text)
  assert.equal(subtitleText(text), text)
})

test('older files use the code page of the language or an explicit one', () => {
  const arabic = new Uint8Array([0xd3, 0xe1, 0xc7, 0xe3])
  assert.equal(subtitleText(arabic, undefined, 'ar-SY'), 'سلام')
  assert.equal(subtitleText(arabic.buffer, 'windows-1256', 'en'), 'سلام')
  assert.equal(subtitleText(new Uint8Array([0x63, 0x61, 0x66, 0xe9]), undefined, 'en-GB'), 'café')
  assert.equal(subtitleEncoding(arabic, 'zh-TW'), 'big5')
  assert.equal(subtitleEncoding(arabic, 'zh-CN'), 'gb18030')
  assert.throws(() => subtitleText(new Uint8Array(4 * 1024 * 1024 + 1)), RangeError)
  assert.throws(() => subtitleText(arabic, 'no-such-encoding'), RangeError)
})
