// Lab only. Run the same software decode, audio scheduling and presentation
// loop on both routes. Only the location of the video loop changes. This
// experiment assumes the fixed 30 fps marker fixtures.
export async function prepareWorkerOutput({ offThread, capacity, width, height }) {
  if (![6, 14, 24, 30].includes(capacity)) throw Error('Invalid marker queue size')
  function presenter(canvas, acknowledge) {
    const context = canvas.getContext('2d', { alpha: false })
    const frames = []
    let origin,
      pending = false
    const wake = () => {
      if (pending || origin === undefined || !frames.length) return
      pending = true
      requestAnimationFrame(() => {
        pending = false
        const wall = performance.timeOrigin + performance.now()
        const due = (wall - origin) / 1000
        while (frames.length && frames[0].position <= due) {
          const { frame, position } = frames.shift()
          const skip = frames.length > 0 && frames[0].position <= due
          try {
            if (!skip) context.drawImage(frame, 0, 0)
          } finally {
            frame.close()
          }
          acknowledge([position, wall, due, skip])
        }
        wake()
      })
    }
    return (data) => {
      if (data.frame) frames.push(data)
      else origin = data.origin
      wake()
    }
  }
  function launch(create) {
    let send
    self.onmessage = ({ data }) => {
      if (data.canvas) send = create(data.canvas, (record) => self.postMessage(record))
      else send(data)
    }
  }
  const { decodeFile } = await import('/bench/index.js')
  const file = document.querySelector('input').files[0]
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  document.querySelector('main').append(canvas)
  const audio = new AudioContext({ sampleRate: 48000 })
  const gain = audio.createGain()
  gain.connect(audio.destination)
  await audio.resume()
  let worker,
    send,
    pending = 0,
    peak = 0,
    release,
    begin,
    start
  let fail
  const failure = new Promise((_, reject) => {
    fail = reject
  })
  const records = [],
    sizes = []
  let bytes = 0,
    peakBytes = 0,
    format

  const acknowledge = (record) => {
    records.push(record)
    bytes -= sizes.shift()
    pending--
    release?.()
    release = undefined
  }
  if (offThread) {
    const script = '(' + launch.toString() + ')(' + presenter.toString() + ')'
    const url = URL.createObjectURL(new Blob([script], { type: 'text/javascript' }))
    try {
      worker = new Worker(url)
    } finally {
      URL.revokeObjectURL(url)
    }
    worker.onerror = (event) => fail(Error(event.message))
    worker.onmessage = ({ data }) => acknowledge(data)
    const target = canvas.transferControlToOffscreen()
    worker.postMessage({ canvas: target }, [target])
    send = (data) => worker.postMessage(data, data.frame ? [data.frame] : [])
  } else send = presenter(canvas, acknowledge)
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  const playing = new Promise((resolve) => {
    begin = resolve
  })
  let primedVideo, primedAudio
  const ready = Promise.all([
    new Promise((resolve) => {
      primedVideo = resolve
    }),
    new Promise((resolve) => {
      primedAudio = resolve
    }),
  ])
  const blocks = []
  const schedule = ({ position, buffer }) => {
    const node = audio.createBufferSource()
    node.buffer = buffer
    node.connect(gain)
    const when = start + position
    if (when < audio.currentTime) throw Error('Late audio submission')
    node.start(when)
  }
  const result = decodeFile(file, {
    end: 12,
    async onVideo(frame, position) {
      if (frame.displayWidth !== width || frame.displayHeight !== height)
        throw Error('Unexpected marker dimensions')
      format ??= frame.format
      if (!format || frame.format !== format) throw Error('Missing or changed frame format')
      const size = frame.allocationSize()
      if (!Number.isSafeInteger(size) || size <= 0) throw Error('Invalid frame size')
      sizes.push(size)
      bytes += size
      peakBytes = Math.max(peakBytes, bytes)
      const loan = frame.clone()
      try {
        send({ frame: loan, position })
      } catch (error) {
        loan.close()
        throw error
      }
      pending++
      peak = Math.max(peak, pending)
      if (pending >= capacity) {
        primedVideo()
        await new Promise((resolve) => {
          release = resolve
        })
      }
    },
    async onAudio({ sampleRate, position, planes }) {
      if (sampleRate !== 48000 || planes.length !== 1) throw Error('Unexpected marker audio')
      const buffer = new AudioBuffer({ sampleRate, length: planes[0].length, numberOfChannels: 1 })
      buffer.copyToChannel(planes[0], 0)
      if (start === undefined) {
        blocks.push({ position, buffer })
        if (position + buffer.duration >= 1) {
          primedAudio()
          await playing
        }
      } else {
        while (start + position - audio.currentTime > 1) await wait(10)
        schedule({ position, buffer })
      }
    },
  })
  result.catch(fail)
  const timeout = (ms) =>
    wait(ms).then(() => {
      throw Error('Worker output timed out')
    })
  await Promise.race([ready, failure, timeout(5000)])
  const anchor = () =>
    send({
      origin: performance.timeOrigin + performance.now() + (start - audio.currentTime) * 1000,
    })
  window.outputTrial = {
    start() {
      start = audio.currentTime + 0.1
      anchor()
      for (const block of blocks) schedule(block)
      blocks.length = 0
      begin()
    },
    position() {
      anchor()
      return audio.currentTime - start
    },
    async finish() {
      const counts = await Promise.race([result, failure, timeout(2000)])
      const deadline = performance.now() + 1500
      while (pending && performance.now() < deadline) await wait(10)
      if (pending || counts.pictures !== 360 || records.length !== 360 || counts.samples !== 576000)
        throw Error(
          'Incomplete output ' + JSON.stringify({ counts, pending, received: records.length }),
        )
      if (records.some(([at], i) => Math.abs(at - i / 30) > 0.000002))
        throw Error('Wrong picture order')
      if (peak !== capacity || bytes !== 0 || sizes.length)
        throw Error('Unexpected marker queue depth ' + peak)
      return { counts, peak, records, format, peakBytes }
    },
    async shutdown() {
      worker?.terminate()
      await audio.close()
    },
  }
}
