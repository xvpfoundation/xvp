import assert from 'node:assert/strict'

// Use actual local peers and synthetic sources. No camera, microphone,
// signaling service or external STUN/TURN endpoint is involved.
export async function checkPeer(page) {
  const available = await page.evaluate(() => typeof RTCPeerConnection === 'function')
  if (!available) {
    console.log('Skipped WebRTC loopback because RTCPeerConnection is unavailable')
    return
  }
  const result = await page.evaluate(async () => {
    const p = window.player
    const a = new RTCPeerConnection({ iceServers: [] })
    const b = new RTCPeerConnection({ iceServers: [] })
    const context = new AudioContext()
    const canvas = document.createElement('canvas')
    canvas.width = 160
    canvas.height = 90
    const paint = canvas.getContext('2d')
    const source = canvas.captureStream(20)
    const destination = context.createMediaStreamDestination()
    const tone = context.createOscillator()
    tone.connect(destination)
    tone.start()
    source.addTrack(destination.stream.getAudioTracks()[0])
    let step = 0
    const tick = setInterval(() => {
      paint.fillStyle = step++ % 10 < 5 ? '#20ed20' : '#ee2020'
      paint.fillRect(0, 0, 160, 90)
    }, 50)
    const remote = new MediaStream()
    b.ontrack = (event) => remote.addTrack(event.track)
    const until = async (fn, label) => {
      const end = performance.now() + 7000
      while (!fn()) {
        if (performance.now() > end)
          throw new Error(
            'Timed out waiting for ' +
              label +
              ' ' +
              [a.iceGatheringState, b.iceGatheringState, a.connectionState, b.connectionState].join(
                '/',
              ),
          )
        await new Promise((resolve) => setTimeout(resolve, 25))
      }
    }
    let candidateError = false
    const connect = async (from, to, description) => {
      const queued = []
      let ready = false
      from.onicecandidate = ({ candidate }) => {
        if (!candidate) return
        if (!ready) queued.push(candidate)
        else
          void to.addIceCandidate(candidate).catch(() => {
            candidateError = true
          })
      }
      await from.setLocalDescription(description)
      await to.setRemoteDescription(description)
      for (const candidate of queued) await to.addIceCandidate(candidate)
      ready = true
    }
    const expect = (ok, label) => {
      if (!ok) throw Error(label)
    }
    const open = async (stream) => {
      let timer
      try {
        await Promise.race([
          p.open(stream),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(Error('Stream open timed out')), 8000)
          }),
        ])
      } finally {
        clearTimeout(timer)
      }
    }
    try {
      await context.resume()
      for (const track of source.getTracks()) a.addTrack(track, source)
      await connect(a, b, await a.createOffer())
      await connect(b, a, await b.createAnswer())
      await until(
        () => remote.getTracks().length === 2 && remote.getTracks().every((t) => !t.muted),
        'remote tracks',
      )
      expect(!candidateError, 'ICE candidate rejected')
      p.volume = 0
      await open(remote)
      const video = document.querySelector('#stage video')
      expect(
        video.srcObject === remote && p.playback.live && p.playback.state === 'paused',
        'initial peer state',
      )
      const invalid = await p.open(new MediaStream()).then(
        () => false,
        (e) => e.name === 'TypeError',
      )
      expect(invalid && video.srcObject === remote, 'inactive stream replaced a working source')
      const analyser = context.createAnalyser()
      context.createMediaStreamSource(remote).connect(analyser)
      const samples = new Float32Array(analyser.fftSize)
      p.play()
      await until(() => p.playback.state === 'playing' && video.videoWidth === 160, 'peer video')
      const probe = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
      const seen = new Set()
      await until(() => {
        probe.drawImage(video, 0, 0, 1, 1)
        const [red, green] = probe.getImageData(0, 0, 1, 1).data
        if (red > 150 && green < 100) seen.add('red')
        if (green > 150 && red < 100) seen.add('green')
        analyser.getFloatTimeDomainData(samples)
        return seen.size === 2 && Math.max(...samples) > 0.01
      }, 'changing pixels and audio signal')
      expect((await p.snapshot()).size > 0, 'missing peer snapshot')
      expect(!p.goLive() && !p.playback.liveWindow, 'unexpected DVR')
      for (const action of [() => p.seek(1), () => (p.playbackRate = 2)]) {
        let rejected = false
        try {
          action()
        } catch {
          rejected = true
        }
        expect(rejected, 'unexpected seek or speed control')
      }
      p.pause()
      await until(() => video.paused && p.playback.state === 'paused', 'pause')
      const received = remote.getTracks()
      const audio = new MediaStream(remote.getAudioTracks())
      await open(audio)
      expect(video.srcObject !== remote && p.playback.audioOnly, 'replacement and audio-only state')
      p.play()
      await until(() => p.playback.state === 'playing', 'audio-only playback')
      audio.removeTrack(received.find((t) => t.kind === 'audio'))
      await until(() => p.playback.state === 'ended', 'ended stream')
      const pending = p.open(remote).catch((e) => e.name)
      await open(remote)
      expect((await pending) === 'AbortError', 'stale open')
      const last = document.querySelector('#stage video')
      await p.shutdown()
      expect(
        last.srcObject === null && received.every((t) => t.readyState === 'live'),
        'host track ownership',
      )
      return { pictures: seen.size, tracks: received.length }
    } finally {
      clearInterval(tick)
      p.destroy()
      for (const track of source.getTracks()) track.stop()
      a.close()
      b.close()
      await context.close()
    }
  })
  assert.deepEqual(result, { pictures: 2, tracks: 2 })
  console.log('Passed WebRTC loopback, audio and video, replacement and track ownership')
}
