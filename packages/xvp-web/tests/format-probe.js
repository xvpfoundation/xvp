// Fixed public profiles only. Probe results describe API support, never
// physical output. Keep this function self-contained for Playwright.
export async function inspectFormats(audio, video) {
  const hints = []
  const flag = (value) => (value === undefined ? '-' : value ? '1' : '0')
  const controls = [
    ['AVC', 'avc1.42E01E'],
    ['AV1', 'av01.0.04M.08'],
    ['AV2', 'av02.0000M'],
    ['AV2I', 'au02.004AH'],
    ['DVPQ', 'dvh1.08.06'],
    ['DVHLG', 'dvh1.08.07'],
    ['AAC', 'mp4a.40.2', 2],
    ['AC4', 'ac-4.02.01.03', 6],
    ['MH', 'mhm1.0x0D', 6],
  ]
  for (const [label, codec, channels] of controls) {
    const kind = channels ? 'audio' : 'video'
    const mime = kind + '/mp4; codecs="' + codec + '"'
    const flags = []
    for (const type of ['file', 'media-source']) {
      const expected =
        type === 'file'
          ? Boolean(document.createElement(kind).canPlayType(mime))
          : globalThis.MediaSource?.isTypeSupported(mime)
      const report = channels
        ? await audio({
            codec,
            type,
            channels,
            sampleRate: 48000,
            bitrate: channels === 2 ? 128000 : 384000,
          })
        : await video({ codec, type, width: 320, height: 180, bitrate: 250000, framerate: 24 })
      if (report.container !== expected) throw Error('Container query mismatch ' + label)
      flags.push(flag(report.container), flag(report.prediction?.supported))
    }
    const decoder = channels ? globalThis.AudioDecoder : globalThis.VideoDecoder
    let supported
    if (decoder) {
      const config = channels
        ? { codec, sampleRate: 48000, numberOfChannels: channels }
        : { codec, codedWidth: 320, codedHeight: 180 }
      try {
        supported = (await decoder.isConfigSupported(config)).supported
      } catch {
        // An unavailable or rejected WebCodecs query is unknown.
      }
    }
    hints.push(label + ' ' + flags.join('') + flag(supported))
  }
  return hints.join(' ')
}
