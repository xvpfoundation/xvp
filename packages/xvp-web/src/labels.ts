import type { ControlLabels } from './sdk'

const en: ControlLabels = {
  language: 'en',
  player: 'Video player',
  output: 'Video output',
  group: 'Playback controls',
  play: 'Play',
  pause: 'Pause',
  replay: 'Replay',
  surface: (action, audio) =>
    ({ play: 'Play', pause: 'Pause', replay: 'Replay' })[action] + (audio ? ' audio' : ' video'),
  seek: 'Seek',
  speed: 'Playback speed',
  volume: 'Volume',
  mute: 'Mute',
  unmute: 'Unmute',
  enterFullscreen: 'Enter fullscreen',
  exitFullscreen: 'Exit fullscreen',
  enterPip: 'Picture in Picture',
  exitPip: 'Exit Picture in Picture',
  live: 'LIVE',
  goLive: 'Go live',
  jumpLive: 'Jump to live',
  replayFive: 'Replay 5s',
  position: (at, end) => at + ' of ' + end,
  fromLive: (lag) => lag + ' from live',
  audioOnly: 'Audio only',
  drop: 'Drop media to play',
  loading: 'Loading…',
  buffering: 'Buffering…',
  reconnecting: 'Reconnecting…',
  pipUnavailable: 'Picture in Picture is unavailable.',
  fullscreenUnavailable: 'Fullscreen is unavailable.',
  snapshotFailed: 'Cannot save this picture.',
}
const fr: ControlLabels = {
  language: 'fr',
  player: 'Lecteur vidéo',
  output: 'Sortie vidéo',
  group: 'Commandes de lecture',
  play: 'Lire',
  pause: 'Pause',
  replay: 'Relire',
  surface: (action, audio) =>
    ({ play: 'Lire', pause: 'Mettre en pause', replay: 'Relire' })[action] +
    (audio ? ' le son' : ' la vidéo'),
  seek: 'Position de lecture',
  speed: 'Vitesse de lecture',
  volume: 'Volume',
  mute: 'Couper le son',
  unmute: 'Rétablir le son',
  enterFullscreen: 'Passer en plein écran',
  exitFullscreen: 'Quitter le plein écran',
  enterPip: 'Image dans l’image',
  exitPip: 'Quitter le mode image dans l’image',
  live: 'DIRECT',
  goLive: 'En direct',
  jumpLive: 'Revenir au direct',
  replayFive: 'Revoir 5 s',
  position: (at, end) => at + ' sur ' + end,
  fromLive: (lag) => lag + ' par rapport au direct',
  audioOnly: 'Audio uniquement',
  drop: 'Déposez un fichier pour le lire',
  loading: 'Chargement…',
  buffering: 'Mise en mémoire tampon…',
  reconnecting: 'Reconnexion…',
  pipUnavailable: 'Le mode image dans l’image est indisponible.',
  fullscreenUnavailable: 'Le plein écran est indisponible.',
  snapshotFailed: 'Impossible d’enregistrer cette image.',
}
const es: ControlLabels = {
  language: 'es',
  player: 'Reproductor de vídeo',
  output: 'Salida de vídeo',
  group: 'Controles de reproducción',
  play: 'Reproducir',
  pause: 'Pausar',
  replay: 'Volver a reproducir',
  surface: (action, audio) =>
    ({ play: 'Reproducir', pause: 'Pausar', replay: 'Volver a reproducir' })[action] +
    (audio ? ' el audio' : ' el vídeo'),
  seek: 'Posición de reproducción',
  speed: 'Velocidad de reproducción',
  volume: 'Volumen',
  mute: 'Silenciar',
  unmute: 'Activar sonido',
  enterFullscreen: 'Ver en pantalla completa',
  exitFullscreen: 'Salir de pantalla completa',
  enterPip: 'Imagen en imagen',
  exitPip: 'Salir de imagen en imagen',
  live: 'DIRECTO',
  goLive: 'En directo',
  jumpLive: 'Volver al directo',
  replayFive: 'Repetir 5 s',
  position: (at, end) => at + ' de ' + end,
  fromLive: (lag) => lag + ' respecto al directo',
  audioOnly: 'Solo audio',
  drop: 'Suelta un archivo para reproducirlo',
  loading: 'Cargando…',
  buffering: 'Almacenando en búfer…',
  reconnecting: 'Reconectando…',
  pipUnavailable: 'El modo imagen en imagen no está disponible.',
  fullscreenUnavailable: 'La pantalla completa no está disponible.',
  snapshotFailed: 'No se pudo guardar la imagen.',
}

export function translated(language: string, overrides: Partial<ControlLabels>): ControlLabels {
  let base = en
  try {
    const tag = new Intl.Locale(language).language
    if (tag === 'es') base = es
    if (tag === 'fr') base = fr
  } catch {
    // Invalid browser or query-string language. Fall back to English.
  }
  // An app may not have loaded all of its words yet.
  const given = Object.entries(overrides).filter(([, value]) => value !== undefined)
  for (const [key, value] of given) {
    if (
      !Object.hasOwn(base, key) ||
      typeof value !== typeof base[key as keyof ControlLabels] ||
      (typeof value === 'string' && !value.trim())
    )
      throw new TypeError('Invalid playback label.')
  }
  const labels = { ...base, ...Object.fromEntries(given) }
  labels.language = new Intl.Locale(labels.language).toString()
  return Object.freeze(labels)
}
