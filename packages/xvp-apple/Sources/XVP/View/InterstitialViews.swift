import SwiftUI

/// Which ad this is, and how much of it is left.
struct InterstitialText: View {
  let item: Interstitial
  @Environment(\.locale) private var locale

  var body: some View {
    HStack(spacing: 6) {
      Text(verbatim: MenuLabels(locale).ad(item.index, of: item.count)).bold()
      if let duration = item.duration {
        Text(verbatim: Stamp.text((duration - item.clock.time).rounded(.up), locale: locale))
          .monospacedDigit().opacity(0.7)
      }
    }
    .font(.callout)
    .lineLimit(1)
    .fixedSize()
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier("xvp.interstitial")
  }
}

/// How far an ad is. Nobody can drag it.
struct InterstitialRail: View {
  let item: Interstitial

  var body: some View {
    Rail(
      range: 0...max(item.duration ?? 0, 0.001), position: item.clock.time, loaded: [],
      isExpanded: false
    )
    .accessibilityHidden(true)
  }
}

struct SkipInterstitialButton: View {
  let player: Player
  let item: Interstitial
  @Environment(\.locale) private var locale

  var body: some View {
    Button(MenuLabels(locale).skipAd, systemImage: "forward.end.fill") {
      player.skipInterstitial()
    }
    .labelStyle(.titleAndIcon)
    .accessibilityIdentifier("xvp.skipInterstitial")
    // It keeps its place from the start, and nobody finds it while it is transparent. A
    // button that is inserted later, or hidden with `accessibilityHidden`, gets the frame of
    // the whole bar in the accessibility tree.
    .opacity(item.offersSkip ? 1 : 0)
    .disabled(!item.offersSkip)
  }
}
