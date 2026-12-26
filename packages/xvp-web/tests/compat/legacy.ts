// Compile this application inside an isolated npm consumer. All operations
// below use the frozen interface, including the listener and request types.
import { createPlayer } from 'xvp-web'
import type * as Old from './web-0.1.0'

const factory: typeof Old.createPlayer = createPlayer

export async function legacy(stage: HTMLElement, play: HTMLButtonElement) {
  const player: Old.XvpPlayer = await factory(stage)
  player.volume = 0
  const points: number[] = []
  const stop = player.subscribe((s: Old.Playback) => {
    if (s.state === 'playing' && points.length < 60) points.push(s.currentTime)
  })
  play.onclick = () => player.play()
  const load = (source: Old.PlaybackSource) => {
    const item: Old.QueueItem = {
      source,
      protocol: 'file',
      options: { requests: { allowedOrigins: [], timeoutMs: 10000 } },
    }
    return player.queue.replace([item])
  }
  return {
    load,
    seek: (time: number) => player.seek(time),
    points,
    close() {
      stop()
      player.destroy()
    },
    player,
  }
}
