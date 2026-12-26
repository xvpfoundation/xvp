// Names and data of the chunks between two places.
function* chunks(file, from, to) {
  for (let at = from; at + 8 <= to;) {
    const size = file.readUInt32LE(at + 4)
    yield { name: file.toString('latin1', at, at + 4), data: file.subarray(at + 8, at + 8 + size) }
    at += 8 + size + (size % 2)
  }
}

function chunk(name, ...parts) {
  const data = Buffer.concat(parts)
  const head = Buffer.from(name + '    ')
  head.writeUInt32LE(data.length, 4)
  return Buffer.concat([head, data, Buffer.alloc(data.length % 2)])
}

const list = (name, kind, ...parts) => chunk(name, Buffer.from(kind), ...parts)

/**
 * Cut the sound of an AVI file into pieces of this many bytes. FFmpeg cuts it between
 * frames, while many programs cut it at any place. The sound needs a constant bitrate.
 */
export function cutSound(file, bytesPerSecond, piece) {
  const parts = {}
  for (const { name, data } of chunks(file, 12, file.length))
    parts[name === 'LIST' ? data.toString('latin1', 0, 4) : name] = data
  const streams = [...chunks(parts.hdrl, 4, parts.hdrl.length)]
  const [video, audio] = streams.filter(({ name }) => name === 'LIST')
  for (const { name, data } of chunks(audio.data, 4, audio.data.length)) {
    // One tick for each byte, and one byte in each block.
    if (name === 'strh')
      for (const [at, value] of [
        [20, 1],
        [24, bytesPerSecond],
        [44, 1],
      ])
        data.writeUInt32LE(value, at)
    if (name === 'strf') data.writeUInt16LE(1, 12)
  }
  const media = [...chunks(parts.movi, 4, parts.movi.length)]
  const sound = Buffer.concat(media.filter(({ name }) => name === '01wb').map(({ data }) => data))
  const pictures = media.filter(({ name }) => name === '00dc')
  const keys = [...Array(parts.idx1.length / 16).keys()]
    .map((row) => parts.idx1.subarray(16 * row, 16 * row + 16))
    .filter((row) => row.toString('latin1', 0, 4) === '00dc')
    .map((row) => row.readUInt32LE(4))
  const movi = []
  const index = []
  let at = 4
  function add(name, data, flags) {
    const whole = chunk(name, data)
    const row = Buffer.from(name.padEnd(16))
    for (const [i, value] of [flags, at, data.length].entries()) row.writeUInt32LE(value, 4 * i + 4)
    index.push(row)
    movi.push(whole)
    at += whole.length
  }
  let used = 0
  pictures.forEach(({ data }, i) => {
    for (; used < ((i + 1) / pictures.length) * sound.length; used += piece)
      add('01wb', sound.subarray(used, used + piece), 16)
    add('00dc', data, keys[i])
  })
  return list(
    'RIFF',
    'AVI ',
    list('LIST', 'hdrl', chunk('LIST', video.data), chunk('LIST', audio.data)),
    list('LIST', 'movi', ...movi),
    chunk('idx1', ...index),
  )
}
