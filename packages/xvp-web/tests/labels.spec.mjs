import { expect, loaded, test, toggle } from './browser.mjs'

const languages = [
  [
    'ar-EG',
    'ar',
    'تشغيل',
    'إيقاف مؤقت',
    'كتم الصوت',
    'إلغاء كتم الصوت',
    'موضع التشغيل',
    'من',
    'تشغيل الفيديو',
    new Intl.NumberFormat('ar').format(1.25) + '×',
  ],
  ['fr-CA', 'en', 'Play', 'Pause', 'Mute', 'Unmute', 'Seek', 'of', 'Play video', '1.25×'],
  ['es-MX', 'en', 'Play', 'Pause', 'Mute', 'Unmute', 'Seek', 'of', 'Play video', '1.25×'],
  ['not a tag', 'en', 'Play', 'Pause', 'Mute', 'Unmute', 'Seek', 'of', 'Play video', '1.25×'],
]
for (const [locale, lang, play, pause, mute, restore, seek, of, start, rate] of languages) {
  test('localized transport ' + locale, async ({ page }) => {
    const errors = []
    page.on('pageerror', (e) => errors.push(e.message))
    await page.goto('/?lang=' + encodeURIComponent(locale))
    const button = page.locator('#play')
    const slider = page.locator('#seek')
    const sound = page.locator('#mute')
    await expect(button).toBeEnabled()
    await expect(button).toHaveAccessibleName(play)
    await expect(page.locator('#stage')).toHaveAttribute('lang', lang)
    await expect(page.locator('#stage')).toHaveCSS('direction', lang === 'ar' ? 'rtl' : 'ltr')
    await expect(slider).toHaveCSS('direction', 'ltr')
    await expect(page.locator('#start')).toHaveAccessibleName(start)
    await expect(slider).toHaveAttribute('max', '60')
    await page.keyboard.press('Shift+>')
    await expect(page.locator('#bump')).toHaveText(rate)
    await page.keyboard.press('Shift+<')
    await expect(slider).toHaveAccessibleName(seek)
    await expect(slider).toHaveAttribute('aria-valuetext', '0:00 ' + of + ' 1:00, Three notes')
    await expect(sound).toHaveAccessibleName(mute)
    await sound.click()
    await expect(sound).toHaveAccessibleName(restore)
    await toggle(page)
    await expect(button).toHaveAccessibleName(pause)
    await page.waitForFunction(() => document.querySelector('xvp-player').currentTime > 0.3)
    await button.click()
    await expect(button).toHaveAccessibleName(play)
    await slider.press('End')
    await expect(slider).toHaveAttribute('aria-valuetext', new RegExp('^1:00 ' + of + ' 1:00, '))
    await slider.press('Home')
    await expect(slider).toHaveAttribute('aria-valuetext', '0:00 ' + of + ' 1:00, Three notes')
    await expect(slider).toBeFocused()
    await expect.poll(() => loaded(page)).toContain('gradient')
    expect(errors).toEqual([])
  })
}
