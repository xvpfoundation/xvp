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
const ar: ControlLabels = {
  language: 'ar',
  player: 'مشغّل الفيديو',
  output: 'إخراج الفيديو',
  group: 'عناصر التحكم في التشغيل',
  play: 'تشغيل',
  pause: 'إيقاف مؤقت',
  replay: 'إعادة التشغيل',
  surface: (action, audio) => {
    const media = audio ? 'الصوت' : 'الفيديو'
    return {
      play: 'تشغيل ' + media,
      pause: 'إيقاف ' + media + ' مؤقتًا',
      replay: 'إعادة تشغيل ' + media,
    }[action]
  },
  seek: 'موضع التشغيل',
  speed: 'سرعة التشغيل',
  volume: 'مستوى الصوت',
  mute: 'كتم الصوت',
  unmute: 'إلغاء كتم الصوت',
  enterFullscreen: 'ملء الشاشة',
  exitFullscreen: 'الخروج من وضع ملء الشاشة',
  enterPip: 'صورة داخل صورة',
  exitPip: 'الخروج من وضع صورة داخل صورة',
  live: 'مباشر',
  goLive: 'العودة إلى البث المباشر',
  jumpLive: 'الانتقال إلى البث المباشر',
  replayFive: 'رجوع ٥ ثوانٍ',
  position: (at, end) => at + ' من ' + end,
  fromLive: (lag) => 'متأخر عن البث المباشر بـ ' + lag,
  audioOnly: 'صوت فقط',
  drop: 'أفلت الملف لتشغيله',
  loading: 'جارٍ التحميل…',
  buffering: 'جارٍ التخزين المؤقت…',
  reconnecting: 'جارٍ إعادة الاتصال…',
  pipUnavailable: 'وضع صورة داخل صورة غير متاح.',
  fullscreenUnavailable: 'وضع ملء الشاشة غير متاح.',
  snapshotFailed: 'تعذّر حفظ الصورة.',
}

export function translated(language: string, overrides: Partial<ControlLabels>): ControlLabels {
  let base = en
  try {
    const tag = new Intl.Locale(language).language
    if (tag === 'ar') base = ar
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
