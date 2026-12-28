import { abortable } from './signals'

const pip = 'picture-in-picture'
type Mode = typeof pip | 'inline'

interface Video extends HTMLVideoElement {
  readonly webkitPresentationMode?: Mode | 'fullscreen'
  webkitSupportsPresentationMode?(mode: Mode): boolean
  webkitSetPresentationMode?(mode: Mode): void
}

export function hasPresentationModes(video: Video = HTMLVideoElement.prototype) {
  return (
    'webkitPresentationMode' in video &&
    typeof video.webkitSetPresentationMode === 'function' &&
    typeof video.webkitSupportsPresentationMode === 'function'
  )
}

function standard(video: Video) {
  return (
    typeof video.requestPictureInPicture === 'function' &&
    typeof document.exitPictureInPicture === 'function'
  )
}

export function canPresent(video?: Video) {
  if (document.pictureInPictureEnabled === false || video?.disablePictureInPicture) return false
  // WebKit can allow the page to present video but decline this particular source.
  if (video?.webkitSupportsPresentationMode?.(pip) === false) return false
  const target = video ?? HTMLVideoElement.prototype
  return standard(target) ? Boolean(document.pictureInPictureEnabled) : hasPresentationModes(target)
}

function ownsWindow(video: Video) {
  const root = video.getRootNode() as Document | ShadowRoot
  return root.pictureInPictureElement === video
}

export function floating(video: Video) {
  return ownsWindow(video) || video.webkitPresentationMode === pip
}

// WebKit reports a change of mode with an event instead of a promise.
async function change(video: Video, mode: Mode) {
  if (video.webkitPresentationMode === mode) return
  const { promise, resolve } = Promise.withResolvers<void>()
  const changed = () => {
    if (video.webkitPresentationMode === mode) resolve()
  }
  video.addEventListener('webkitpresentationmodechanged', changed)
  try {
    video.webkitSetPresentationMode!(mode)
    if (video.webkitPresentationMode !== mode) await abortable(promise, AbortSignal.timeout(4000))
  } finally {
    video.removeEventListener('webkitpresentationmodechanged', changed)
  }
}

export async function present(video: Video) {
  if (!canPresent(video)) throw new Error('Picture in Picture is unavailable.')
  if (standard(video)) return video.requestPictureInPicture()
  await change(video, pip)
  return undefined
}

export async function leave(video: Video) {
  if (ownsWindow(video) && typeof document.exitPictureInPicture === 'function')
    await document.exitPictureInPicture()
  else if (video.webkitPresentationMode === pip) await change(video, 'inline')
}
