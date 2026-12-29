import { translated } from '../labels'
import type { ControlLabels } from '../sdk.js'

// The words of the interface. Those of the transport are in ../labels.
const en = {
  settings: 'Settings',
  back: 'Back',
  close: 'Close',
  more: 'More',
  playlist: 'Playlist',
  place: '{at} of {count}',
  previous: 'Previous',
  next: 'Next',
  quality: 'Quality',
  auto: 'Auto',
  angle: 'Camera angle',
  sound: 'Sound',
  standard: 'Default',
  description: 'Audio description',
  generated: 'Auto-generated',
  translation: 'Translation',
  voices: 'Clearer voices',
  night: 'Even out loud and quiet',
  equalizer: 'Equalizer',
  flat: 'Off',
  voice: 'Voice',
  bass: 'Bass',
  treble: 'Treble',
  soundDelay: 'Sound delay',
  subtitles: 'Subtitles',
  secondLanguage: 'Second language',
  subtitlesOn: 'Turn on subtitles',
  subtitlesOff: 'Turn off subtitles',
  addSubtitles: 'Add a file…',
  unreadable: 'These subtitles can’t be read.',
  aloud: 'Read by screen readers',
  size: 'Size',
  color: 'Color',
  white: 'White',
  yellow: 'Yellow',
  background: 'Background',
  strong: 'Strong',
  light: 'Light',
  none: 'None',
  delay: 'Delay',
  off: 'Off',
  normal: 'Normal',
  chapters: 'Chapters',
  loop: 'Loop',
  thisTitle: 'This title',
  allTitles: 'All titles',
  space: 'Space',
  picture: 'Picture',
  fit: 'Fit',
  contain: 'Whole picture',
  cover: 'Fill the player',
  fill: 'Stretch',
  aspect: 'Aspect ratio',
  original: 'Original',
  zoom: 'Zoom',
  rotation: 'Rotation',
  mirror: 'Mirror',
  brightness: 'Brightness',
  contrast: 'Contrast',
  saturation: 'Saturation',
  save: 'Save this picture',
  reset: 'Reset',
  statistics: 'Statistics',
  shortcuts: 'Keyboard shortcuts',
  backTen: 'Back 10 seconds',
  forwardTen: 'Forward 10 seconds',
  seconds: '{count} s',
  time: 'Time',
  elapsed: 'Show the time so far',
  remaining: 'Show the time left',
  skipIntro: 'Skip intro',
  skipCredits: 'Skip credits',
  floating: 'Playing in Picture in Picture',
  retry: 'Try again',
  skipped: 'Can’t play {name}',
  noTrack: 'That track can’t be played.',
  soundless: 'This device can’t play the sound of this file.',
  noStart: 'The player could not load. Check the connection and try again.',
  network: 'The connection was lost. Check it and try again.',
  http: 'The server did not deliver this video.',
  timeout: 'The server took too long to answer.',
  unsupported: 'This format can’t be played here.',
  media: 'This file is damaged or incomplete.',
  drm: 'This video needs a license that was not granted.',
  playPause: 'Play or pause',
  skipFive: 'Skip 5 seconds',
  skipTen: 'Skip 10 seconds',
  jump: 'Jump to 0–90%',
  frame: 'Previous or next picture',
  slower: 'Slower or faster',
  louder: 'Volume',
  otherTitle: 'Previous or next title',
  thisList: 'This list',
  format: 'Format',
  decoder: 'Decoder',
  reader: 'Read by',
  shown: 'Pictures shown',
  dropped: 'Pictures dropped',
  ahead: 'Loaded ahead',
  stalls: 'Stalls',
  behind: 'Behind live',
}

export type InterfaceWord = keyof typeof en
type Dictionary = Record<InterfaceWord, string>

const ar: Dictionary = {
  settings: 'الإعدادات',
  back: 'رجوع',
  close: 'إغلاق',
  more: 'المزيد',
  playlist: 'قائمة التشغيل',
  place: '{at} من {count}',
  previous: 'السابق',
  next: 'التالي',
  quality: 'الجودة',
  auto: 'تلقائي',
  angle: 'زاوية الكاميرا',
  sound: 'الصوت',
  standard: 'الافتراضي',
  description: 'الوصف الصوتي',
  generated: 'مولّد تلقائيًا',
  translation: 'ترجمة',
  voices: 'توضيح الحوار',
  night: 'موازنة الأصوات العالية والمنخفضة',
  equalizer: 'معادل الصوت',
  flat: 'إيقاف',
  voice: 'صوت بشري',
  bass: 'الترددات المنخفضة',
  treble: 'الترددات العالية',
  soundDelay: 'تأخير الصوت',
  subtitles: 'الترجمة',
  secondLanguage: 'اللغة الثانية',
  subtitlesOn: 'تشغيل الترجمة',
  subtitlesOff: 'إيقاف الترجمة',
  addSubtitles: 'إضافة ملف…',
  unreadable: 'تعذّرت قراءة هذه الترجمة.',
  aloud: 'قراءة الترجمة بقارئ الشاشة',
  size: 'الحجم',
  color: 'اللون',
  white: 'أبيض',
  yellow: 'أصفر',
  background: 'الخلفية',
  strong: 'داكنة',
  light: 'خفيفة',
  none: 'بلا خلفية',
  delay: 'التأخير',
  off: 'إيقاف',
  normal: 'عادي',
  chapters: 'الفصول',
  loop: 'تكرار',
  thisTitle: 'العنصر الحالي',
  allTitles: 'كل العناصر',
  space: 'مفتاح المسافة',
  picture: 'الصورة',
  fit: 'المقاس',
  contain: 'الصورة كاملة',
  cover: 'ملء المشغّل',
  fill: 'تمديد',
  aspect: 'نسبة العرض إلى الارتفاع',
  original: 'الأصلية',
  zoom: 'التكبير',
  rotation: 'التدوير',
  mirror: 'عكس الصورة',
  brightness: 'السطوع',
  contrast: 'التباين',
  saturation: 'التشبع',
  save: 'حفظ هذه الصورة',
  reset: 'إعادة تعيين',
  statistics: 'الإحصاءات',
  shortcuts: 'اختصارات لوحة المفاتيح',
  backTen: 'رجوع ١٠ ثوانٍ',
  forwardTen: 'تقديم ١٠ ثوانٍ',
  seconds: '{count} ث',
  time: 'الوقت',
  elapsed: 'عرض الوقت المنقضي',
  remaining: 'عرض الوقت المتبقي',
  skipIntro: 'تخطي المقدمة',
  skipCredits: 'تخطي شارة النهاية',
  floating: 'قيد التشغيل في وضع صورة داخل صورة',
  retry: 'إعادة المحاولة',
  skipped: 'تعذّر تشغيل ⁨{name}⁩',
  noTrack: 'تعذّر تشغيل هذا المسار.',
  soundless: 'لا يمكن لهذا الجهاز تشغيل صوت الملف.',
  noStart: 'تعذّر تحميل المشغّل. تحقق من الاتصال وأعد المحاولة.',
  network: 'انقطع الاتصال. تحقق منه وأعد المحاولة.',
  http: 'لم يرسل الخادم الفيديو.',
  timeout: 'استغرق الخادم وقتًا طويلًا للرد.',
  unsupported: 'لا يمكن تشغيل هذه الصيغة هنا.',
  media: 'الملف تالف أو غير مكتمل.',
  drm: 'لم يُمنح ترخيص تشغيل الفيديو.',
  playPause: 'تشغيل أو إيقاف مؤقت',
  skipFive: 'تخطي ٥ ثوانٍ',
  skipTen: 'تخطي ١٠ ثوانٍ',
  jump: 'الانتقال إلى ٠–٩٠٪',
  frame: 'الإطار السابق أو التالي',
  slower: 'إبطاء أو تسريع',
  louder: 'مستوى الصوت',
  otherTitle: 'العنصر السابق أو التالي',
  thisList: 'هذه القائمة',
  format: 'الصيغة',
  decoder: 'فك الترميز',
  reader: 'القارئ',
  shown: 'الإطارات المعروضة',
  dropped: 'الإطارات المفقودة',
  ahead: 'المحمّل مسبقًا',
  stalls: 'مرات التوقف',
  behind: 'التأخر عن البث المباشر',
}

export type Overrides = Partial<ControlLabels> & Partial<Dictionary>

/** Everything the interface says in one language, with the words that the page chose. */
export class Words {
  readonly transport: ControlLabels
  readonly rtl: boolean
  private readonly own: Dictionary
  private readonly number: Intl.NumberFormat
  private readonly percentage: Intl.NumberFormat

  constructor(language: string, overrides: Overrides = {}) {
    const given = Object.entries(overrides).filter(([, word]) => word !== undefined)
    const mine = given.filter(([key]) => Object.hasOwn(en, key))
    const theirs = given.filter(([key]) => !Object.hasOwn(en, key))
    this.transport = translated(language, Object.fromEntries(theirs))
    const tag = this.transport.language
    this.rtl = new Intl.Locale(tag).language === 'ar'
    this.own = {
      ...(this.rtl ? ar : en),
      ...Object.fromEntries(mine),
    }
    this.number = new Intl.NumberFormat(tag, { maximumFractionDigits: 2 })
    this.percentage = new Intl.NumberFormat(tag, { style: 'percent' })
  }

  /** A word, with its gaps filled. */
  say(word: InterfaceWord, gaps: Record<string, string | number> = {}) {
    return this.own[word].replace(/\{(\w+)\}/g, (_, name: string) => {
      const value = gaps[name]
      return typeof value === 'number' ? this.number.format(value) : (value ?? '')
    })
  }

  speed(rate: number) {
    return rate === 1 ? this.own.normal : this.number.format(rate) + '×'
  }

  percent(fraction: number) {
    return this.percentage.format(fraction)
  }

  /** A distance in time, with its sign. */
  offset(seconds: number) {
    const sign = seconds < 0 ? '−' : seconds > 0 ? '+' : ''
    return sign + this.say('seconds', { count: Math.abs(seconds) })
  }
}
