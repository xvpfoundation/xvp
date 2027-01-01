import type {} from 'xvp-web/react'
import type { XvpPlayerElement } from 'xvp-web/player'

const ref: { current: XvpPlayerElement | null } = { current: null }

export const page = (
  <xvp-player
    ref={ref}
    className="wide"
    src="/film.mp4"
    start={90}
    muted
    playbackRate={1.5}
    options={{ protocol: 'hls' }}
    onClick={({ currentTarget }) => currentTarget.pause()}
    onstatechange={({ detail }) => detail.previous === 'playing'}
    onplaying={(event) => event.type}
  >
    <track kind="subtitles" src="/film.en.vtt" />
  </xvp-player>
)

export const wrong = [
  // @ts-expect-error The place to start is a number.
  <xvp-player start="soon" />,
  // @ts-expect-error The speed is a number.
  <xvp-player playbackRate="fast" />,
  // @ts-expect-error There is no such property.
  <xvp-player scr="/film.mp4" />,
  // @ts-expect-error The detail says what changed.
  <xvp-player ontimeupdate={({ detail }) => detail.nothing} />,
]
