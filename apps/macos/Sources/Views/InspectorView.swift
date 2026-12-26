import SwiftUI
import XVP

/// Says what the film in front is made of, and how it plays.
struct InspectorView: View {
  var body: some View {
    let session = Windows.shared.front
    Group {
      if let session, session.url != nil {
        ScrollView {
          VStack(alignment: .leading, spacing: 0) {
            FileFacts(session: session)
            if let track = session.player.currentVideoTrack {
              FactSection(title: "Video", key: "video") {
                PictureFacts(track: track, size: session.player.pictureSize)
              }
            }
            if let track = session.player.selectedAudioTrack {
              FactSection(title: "Audio", key: "audio") { SoundFacts(track: track) }
            }
            PlaybackFacts(
              player: session.player, usesNetwork: session.url?.isFileURL == false)
          }
          .padding(.vertical, 6)
        }
        .scrollBounceBehavior(.basedOnSize)
      } else {
        ContentUnavailableView("No Film", systemImage: "info.circle")
      }
    }
    .font(.subheadline)
    .frame(minWidth: 270, idealWidth: 290, minHeight: 260, idealHeight: 480)
  }
}

/// A part that closes, and stays closed the next time.
private struct FactSection<Content: View>: View {
  let title: String
  private let isLast: Bool
  @AppStorage private var isOpen: Bool
  private let content: Content

  init(
    title: String, key: String, isLast: Bool = false, @ViewBuilder content: () -> Content
  ) {
    self.title = title
    self.isLast = isLast
    _isOpen = AppStorage(wrappedValue: true, "inspector." + key)
    self.content = content()
  }

  var body: some View {
    DisclosureGroup(isExpanded: $isOpen) {
      Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 8, verticalSpacing: 5) {
        content
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.top, 4).padding(.bottom, 6)
    } label: {
      Text(title).fontWeight(.semibold).lineLimit(1).truncationMode(.middle)
    }
    .padding(.horizontal, 12).padding(.vertical, 5)
    if !isLast { Divider().padding(.horizontal, 12) }
  }
}

private struct Fact: View {
  let name: LocalizedStringKey
  let value: String?

  init(_ name: LocalizedStringKey, _ value: String?) {
    self.name = name
    self.value = value
  }

  var body: some View {
    if let value, !value.isEmpty {
      GridRow {
        Text(name).foregroundStyle(.secondary).fixedSize()
          .frame(width: 88, alignment: .trailing)
        Text(value).monospacedDigit().textSelection(.enabled)
          .fixedSize(horizontal: false, vertical: true)
      }
      .accessibilityElement(children: .combine)
    }
  }
}

private struct FileFacts: View {
  let session: Session
  @State private var size: String?

  var body: some View {
    let player = session.player
    let tags = player.info.tags
    FactSection(title: session.title, key: "file") {
      Fact("Kind", kind)
      Fact("Length", player.duration.map { Timecode.text($0) } ?? (player.isLive ? "Live" : nil))
      Fact("Size", size)
      // The name of the window says it already.
      Fact("Title", player.info.title == session.title ? nil : player.info.title)
      Fact("Artist", tags["artist"])
      Fact("Album", tags["album"])
      Fact("Chapters", session.chapters.isEmpty ? nil : "\(session.chapters.count)")
      Fact("Where", place)
    }
    .task(id: session.url) {
      size = nil
      guard let url = session.url, url.isFileURL else { return }
      let bytes = await MediaFiles.size(of: url)
      size = bytes.map { $0.formatted(.byteCount(style: .file)) }
    }
  }

  private var kind: String? {
    guard let url = session.url else { return nil }
    return url.pathExtension.isEmpty ? nil : url.pathExtension.uppercased()
  }

  private var place: String? {
    guard let url = session.url else { return nil }
    guard url.isFileURL else { return url.host() }
    let folder = url.deletingLastPathComponent().path(percentEncoded: false)
    return (folder as NSString).abbreviatingWithTildeInPath
  }
}

private struct PictureFacts: View {
  let track: MediaTrack
  /// Of the picture that shows, for a track that does not say its own.
  let size: CGSize?

  var body: some View {
    Fact("Format", track.codecName)
    Fact("Pixels", (track.size ?? size).map { "\(Int($0.width)) × \(Int($0.height))" })
    Fact(
      "Frame rate",
      track.frameRate.map { $0.formatted(.number.precision(.fractionLength(0...3))) + " fps" })
    Fact("Range", range)
    Fact("Data rate", Amount.rate(track.bitrate))
  }

  private var range: String? {
    switch track.dynamicRange {
    case .standard: "SDR"
    case .hlg: "HDR (HLG)"
    case .pq: "HDR (PQ)"
    case nil: nil
    }
  }
}

private struct SoundFacts: View {
  let track: MediaTrack

  var body: some View {
    Fact("Format", track.codecName)
    Fact("Channels", ChannelName.of(track.channels))
    Fact("Data rate", Amount.rate(track.bitrate))
    Fact("Language", language)
  }

  private var language: String? {
    // “und” says that nobody wrote it down, and “zxx” that nobody speaks.
    guard !["", "und", "zxx"].contains(track.language) else { return nil }
    return Locale.current.localizedString(forIdentifier: track.language) ?? track.language
  }
}

/// Numbers that change while the film plays.
private struct PlaybackFacts: View {
  let player: Player
  let usesNetwork: Bool
  @State private var numbers: PlaybackStatistics?

  var body: some View {
    FactSection(title: "Playback", key: "playback", isLast: true) {
      Fact("Played by", route)
      if let numbers {
        if numbers.frames > 0 {
          Fact("Frames", numbers.frames.formatted())
          Fact("Dropped", numbers.droppedFrames.formatted())
        }
        Fact(
          "Loaded ahead",
          numbers.bufferedAhead.formatted(.number.precision(.fractionLength(0))) + " s")
        if numbers.bytesInMemory > 0 {
          Fact("In memory", Int64(numbers.bytesInMemory).formatted(.byteCount(style: .memory)))
        }
        if usesNetwork { Fact("Network", Amount.rate(numbers.networkSpeed)) }
        if numbers.stalls > 0 { Fact("Waits", numbers.stalls.formatted()) }
      }
    }
    .task(id: ObjectIdentifier(player)) {
      while !Task.isCancelled {
        numbers = await player.statistics()
        try? await Task.sleep(for: .seconds(1))
      }
    }
  }

  private var route: String? {
    switch player.activeRoute {
    case .engine: "XVP engine"
    case .reader: "XVP reader"
    case .system: "AVPlayer"
    case nil: nil
    }
  }
}

private enum Amount {
  /// Of bits in a second.
  static func rate(_ bits: Int?) -> String? { rate(bits.map(Double.init)) }

  static func rate(_ bits: Double?) -> String? {
    guard let bits, bits > 0 else { return nil }
    return bits < 1_000_000
      ? (bits / 1000).formatted(.number.precision(.fractionLength(0))) + " kbit/s"
      : (bits / 1_000_000).formatted(.number.precision(.fractionLength(1))) + " Mbit/s"
  }
}
