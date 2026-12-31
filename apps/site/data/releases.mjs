// Change the version here after a release. GitHub resolves the Mac disk image
// by its stable asset name, even between a release and the next site build.
export const releases = 'https://github.com/xvpfoundation/xvp/releases'

const version = '0.4.0'

export const latest = {
  version,
  players: {
    web: {
      label: 'Open the web player',
      url: 'https://xvp.app/',
      detail: 'Nothing to install',
    },
    macos: {
      label: 'Get the macOS app',
      url: `${releases}/latest/download/XVP-macOS.dmg`,
      detail: 'macOS 15 or later, Apple silicon',
      brew: 'brew install --cask xvpfoundation/tap/xvp',
    },
    // An iPhone and an Apple TV take apps only from the App Store or from Xcode.
    ios: {
      label: 'Get the iOS app',
      url: releases,
      detail: 'iOS 18 or later, built with Xcode',
    },
    tvos: {
      label: 'Get the tvOS app',
      url: releases,
      detail: 'tvOS 18 or later, built with Xcode',
    },
    android: {
      label: 'Get the Android app',
      url: releases,
      detail: 'Android 8 or later, ARM64 or x86-64',
    },
  },
  // `file` is what to take from that page, and `install` adds it to a project. npm has the web SDK, and Maven
  // Central the Android SDK.
  sdks: {
    web: {
      name: 'Web SDK',
      language: 'TypeScript',
      file: `xvp-web-${version}.tgz`,
      install: 'npm install --save-exact xvp-web',
      shell: 'Terminal',
    },
    apple: {
      name: 'Apple SDK',
      language: 'Swift',
      file: 'XVP-Apple.zip',
      install: `.package(\n  url: "https://github.com/xvpfoundation/xvp",\n  from: "${version}"\n)`,
      shell: 'Package.swift',
    },
    android: {
      name: 'Android SDK',
      language: 'Kotlin',
      file: 'XVP-Android.zip',
      install: `implementation("com.xvpfoundation.xvp:xvp-android-ui:${version}")`,
      shell: 'build.gradle.kts',
      // What xvp-android adds to an app for one type of processor. Before the last
      // measurement, so only roughly.
      size: '2 to 3 MB',
      // What an app can take, each as com.xvpfoundation.xvp:<name>. See the README of
      // packages/xvp-android.
      artifacts: [
        [
          'xvp-android-ui',
          'A finished player for Compose, its parts, and the same player as a view. The core comes with it.',
        ],
        ['xvp-android', 'The core: the player with its engine, and a view without controls.'],
        [
          'xvp-android-session',
          'Sound in the background, with the notification, the lock screen, headphones and cars.',
        ],
        [
          'xvp-android-media3',
          'Lets an XVP player stand in as a Player of Media3, for an app that already uses Media3.',
        ],
        [
          'xvp-android-downloads',
          'Keeps films and streams on the device, for watching without a network.',
        ],
        [
          'xvp-android-ffmpeg',
          'FFmpeg and dav1d for rare formats. The player finds them by itself.',
        ],
        ['xvp-android-test', 'A simulated player for the tests of your app, without a device.'],
      ],
    },
  },
}
