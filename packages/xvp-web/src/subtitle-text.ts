// Older subtitle files name no encoding. A byte order mark or valid UTF-8
// settles most of them. The rest were usually saved in the code page of the
// reader's own language.
const PAGES: Record<string, string> = {
  ar: 'windows-1256',
  fa: 'windows-1256',
  ur: 'windows-1256',
  he: 'windows-1255',
  el: 'windows-1253',
  tr: 'windows-1254',
  az: 'windows-1254',
  vi: 'windows-1258',
  th: 'windows-874',
  ja: 'shift_jis',
  ko: 'euc-kr',
  zh: 'gb18030',
  ...Object.fromEntries(['et', 'lv', 'lt'].map((code) => [code, 'windows-1257'])),
  ...Object.fromEntries(['ru', 'uk', 'be', 'bg', 'mk', 'sr'].map((code) => [code, 'windows-1251'])),
  ...Object.fromEntries(
    ['cs', 'hr', 'hu', 'pl', 'ro', 'sk', 'sl', 'sq', 'bs'].map((code) => [code, 'windows-1250']),
  ),
}

/** The encoding of subtitle bytes. `language` picks the fallback code page. */
export function subtitleEncoding(bytes: Uint8Array, language: string) {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return 'utf-16le'
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return 'utf-16be'
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(bytes)
    return 'utf-8'
  } catch {
    if (/^zh-(tw|hk|mo|hant)/i.test(language)) return 'big5'
    return PAGES[language.slice(0, 2).toLowerCase()] ?? 'windows-1252'
  }
}

/** Decode a subtitle document. Text that is already decoded passes through. */
export function subtitleText(
  document: string | ArrayBuffer | Uint8Array,
  encoding?: string,
  language: string = globalThis.navigator?.language ?? 'en',
) {
  if (typeof document === 'string') return document
  if (document.byteLength > 4 * 1024 * 1024) throw new RangeError('Subtitles exceed 2 MiB.')
  const bytes = document instanceof Uint8Array ? document : new Uint8Array(document)
  return new TextDecoder(encoding ?? subtitleEncoding(bytes, language)).decode(bytes)
}
