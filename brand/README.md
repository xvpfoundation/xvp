# XVP Flow

![XVP Flow logo and palette](preview.png)

Two curves meet at the center of the X. Keep the space around the logo clear. On Top Shelf, center it on solid deep green. Write **XVP** in uppercase in names, titles and accessibility labels.

## Artwork

Open [index.html](index.html) locally to preview the identity. Open an export in its own tab and use Save As. The site gallery downloads the selected artwork directly. The [master SVG](master.svg) contains the original paths, including the lettering. No font installation is needed.

| Use                        | Artwork                                                                          |
| -------------------------- | -------------------------------------------------------------------------------- |
| App headers and dark pages | [Mint and white](svg/lockup-on-dark.svg) · [Stacked](svg/stacked-on-dark.svg)    |
| Light pages and print      | [Teal and ink](svg/lockup-on-light.svg) · [Stacked](svg/stacked-on-light.svg)    |
| Single color               | [White](svg/lockup-white.svg) · [Ink](svg/lockup-ink.svg)                        |
| Compact surfaces           | [Symbol](svg/mark.svg) · [Favicon](svg/favicon.svg) · [App tile](svg/app.svg)    |
| Type only                  | [White](svg/wordmark-white.svg) · [Ink](svg/wordmark-ink.svg)                    |
| iOS appearances            | [Default](svg/app.svg) · [Dark](svg/app-dark.svg) · [Tinted](svg/app-tinted.svg) |
| Raster exports             | [All PNGs](png/) · [1024 px app tile](png/app.png)                               |

Keep the horizontal logo at least 80 px wide. Below that, use the symbol down to 16 px. Leave at least a quarter of the symbol height clear around the artwork. Scale proportionally and keep the X and letters together at their original spacing. Use a solid field over busy imagery. The square app tile leaves masking to the platform.

## Interface

- Use mint `#67F9D1` for primary actions on ink `#111114`. Pair mint fills with deep green `#102E2A` labels. Set primary text in soft white `#FAF9FC`.
- On white, use teal `#08765E` for the symbol, links and actions. Reserve mint for dark backgrounds or filled controls.
- Use the platform system font for UI text, semibold labels and tabular digits for timecodes. Use the drawn wordmark only for the name.
- Keep video unobstructed. Place branding in headers, launchers and empty states. Retain native focus, playback controls and motion preferences.

## Platform artwork

The [platform guide](index.html#platforms) pairs each download with previews and placement guidance. These files contain artwork for the players. Windows and Linux are planned, and their packs are proposals for integration.

| Platform                        | Files and use                                                                                                                                                 |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Web](kits/xvp-web.zip)         | SVG and PNG favicons, 180 px touch icon, horizontal logos and compact symbols for both themes.                                                                |
| [iOS](kits/xvp-ios.zip)         | Brand.xcassets with 1024 px default, dark and tinted sources and a vector header logo.                                                                        |
| [macOS](kits/XVP.icns)          | Ten icon sizes and scales with transparent margins for Finder and the Dock.                                                                                   |
| [tvOS](kits/xvp-tvos.zip)       | Layered Home Screen icons, vector header and centered Top Shelf artwork. The 1920 × 720 and 2320 × 720 designs each include an SVG source and two PNG scales. |
| [Android](kits/xvp-android.zip) | Adaptive launcher, monochrome layer, header vectors and background color for API 26 and later.                                                                |
| [Windows](kits/xvp-windows.zip) | [Proposed Win32 and packaged app artwork](platforms/windows/README.md) with a 14-size ICO and 42 PNGs.                                                        |
| [Linux](kits/xvp-linux.zip)     | [Proposed hicolor tree](platforms/linux/README.md) with a launcher SVG, a symbolic SVG and six PNGs.                                                          |

## Rebuild

Run commands from the repository root with the root and `apps/site` dependencies installed.

- `node brand/platforms.mjs` regenerates the TV banners, Windows and Linux artwork and this cover from the same master. It uses the workspace canvas dependency.
- `node brand/export.mjs` regenerates the SVG, PNG and Web assets with librsvg. On macOS, `node brand/native.mjs` runs both generators and rebuilds the Apple catalogs, ICNS, previews and Android vectors.
- `node apps/site/guide.mjs` refreshes the offline downloads under `brand/kits`. The two planned desktop packs include their integration notes.
- `npm run build --prefix apps/site` builds the live guide and assembles the packs directly from the source files. The [browser checks](../apps/site/guide.browser.mjs) compare them with the offline copies.

Keep the two named paths in the master and update the placement constants in the generators if the geometry changes. The inline Web favicons mirror [favicon.svg](svg/favicon.svg).

## Guide examples

The comparisons in [Logo usage](index.html#usage) use the official artwork with local CSS treatments. Keep those treatments out of the exports. The two stills in `examples/` come from [Night Signal](../samples/night-signal.mp4) at 17 and 24 seconds.

For implementation, check [Windows icon construction](https://learn.microsoft.com/en-us/windows/apps/design/iconography/app-icon-construction), [GNOME app icons](https://developer.gnome.org/hig/guidelines/app-icons.html) and the [freedesktop icon theme specification](https://specifications.freedesktop.org/icon-theme/latest/). Check masks and focus against [Apple app icons](https://developer.apple.com/design/human-interface-guidelines/app-icons) and [Android adaptive icons](https://developer.android.com/develop/ui/compose/system/icon_design_adaptive).
