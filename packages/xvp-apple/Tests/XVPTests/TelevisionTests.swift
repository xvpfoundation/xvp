#if os(tvOS)
  import AVFoundation
  import Testing
  import UIKit

  @testable import XVP

  extension CodecTests {
    @Test func onlyFullScreenPlaybackRequestsTheMeasuredFilmRate() async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = false
      try await player.open(clip, autoplay: true, decoding: .software, options: options)
      let renderer = try #require(player.software)
      let profile = renderer.displayProfile
      try await wait(player) { renderer.videoFrames >= 24 }
      #expect(profile.criteria == nil)
      profile.begin()
      defer { profile.end() }
      try await wait(player) { profile.criteria != nil }
      let first = try #require(profile.criteria)
      #expect(profile.rate == 24)
      try await wait(player) { renderer.videoFrames >= 72 }
      #expect(profile.criteria === first)
      player.pause()
      try await player.seek(to: 0.3)
      #expect(profile.criteria === first)
      player.close()
      #expect(profile.criteria == nil)
      #expect(profile.rate == 0)
    }
  }

  @MainActor
  struct TelevisionTests {
    private let root = UIView(frame: CGRect(x: 0, y: 0, width: 1920, height: 1080))
    private let inline = SampleView.Surface(frame: CGRect(x: 0, y: 0, width: 480, height: 270))
    private let expanded = SampleView.Surface(frame: CGRect(x: 0, y: 0, width: 1920, height: 1080))
    private let display = AVSampleBufferDisplayLayer()

    init() {
      root.addSubview(inline)
      root.addSubview(expanded)
      inline.attach(display)
      inline.layoutIfNeeded()
      expanded.attach(display)
      expanded.layoutIfNeeded()
    }

    @Test func bufferAnnouncementStopsAtHolesAndTheLiveEdge() {
      let spans = [106.0..<110, 117.0..<130]
      let range = 100.0...120.0
      func label(_ time: Double) -> String {
        XVPPlaybackTimeline.accessibilityText(
          position: time, range: range, spans: spans, locale: Locale(identifier: "en-US"))
      }
      #expect(label(107).hasSuffix("3 seconds buffered"))
      #expect(label(109).hasSuffix("1 second buffered"))
      #expect(label(109.75).hasSuffix("less than 1 second buffered"))
      #expect(label(110).hasSuffix("0 seconds buffered"))
      #expect(label(116).hasSuffix("0 seconds buffered"))
      #expect(label(118).hasSuffix("2 seconds buffered"))
      #expect(label(120).hasSuffix("0 seconds buffered"))
    }

    @Test func localizedRemoteBufferAnnouncements() {
      func label(_ region: String, _ time: Double) -> String {
        XVPPlaybackTimeline.accessibilityText(
          position: time, range: 100...120, spans: [106..<110, 117..<130],
          locale: Locale(identifier: region))
      }
      #expect(label("fr-CA", 107).hasSuffix("3 seconds buffered"))
      #expect(label("fr-CA", 109.75).hasSuffix("less than 1 second buffered"))
      #expect(label("es-MX", 109).hasSuffix("1 second buffered"))
      #expect(label("es-MX", 115).hasSuffix("0 seconds buffered"))
      #expect(label("ar-EG", 109).hasSuffix("ثانية واحدة مؤقتًا"))
      #expect(label("ar-EG", 118).hasSuffix("ثانيتين مؤقتًا"))
      #expect(label("ar-EG", 107).hasSuffix("ثوانٍ مؤقتًا"))
      #expect(label("ar-EG", .infinity) == "غير متاح")
      #expect(label("nl-NL", 107).hasSuffix("3 seconds buffered"))
      #expect(label("de-DE", 107).hasSuffix("3 seconds buffered"))
    }

    @Test func pausedInlinePictureReturnsWhenTemporaryHostDisappears() {
      // SwiftUI updates the inline view before removing the expanded one.
      inline.attach(display)
      inline.setNeedsLayout()
      inline.layoutIfNeeded()
      #expect(display.superlayer === expanded.layer)
      #expect(display.frame == expanded.bounds)

      expanded.attach(nil)
      // No new picture, display tick or SwiftUI update after dismantle.
      #expect(display.superlayer === inline.layer)
      inline.layoutIfNeeded()
      #expect(display.frame == inline.bounds)
    }

    @Test func removingInlineFirstDoesNotDetachExpandedPicture() {
      inline.attach(nil)
      #expect(display.superlayer === expanded.layer)
      expanded.attach(nil)
      #expect(display.superlayer == nil)
    }

    @Test(arguments: [false, true])
    func rendererReplacementPreservesExpandedPicture(_ expandedFirst: Bool) {
      let replacement = AVSampleBufferDisplayLayer()
      if expandedFirst {
        expanded.attach(replacement)
        inline.attach(replacement)
      } else {
        inline.attach(replacement)
        expanded.attach(replacement)
      }
      inline.layoutIfNeeded()
      expanded.layoutIfNeeded()
      #expect(display.superlayer == nil)
      #expect(replacement.superlayer === expanded.layer)
      #expect(replacement.frame == expanded.bounds)

      expanded.attach(nil)
      inline.layoutIfNeeded()
      #expect(replacement.superlayer === inline.layer)
      #expect(replacement.frame == inline.bounds)
    }

    @Test func rendererReplacementPreservesIntermediateReturnPath() {
      let newest = SampleView.Surface(frame: root.bounds)
      root.addSubview(newest)
      newest.attach(display)
      let replacement = AVSampleBufferDisplayLayer()
      newest.attach(replacement)
      inline.attach(replacement)
      expanded.attach(replacement)
      #expect(display.superlayer == nil)
      #expect(replacement.superlayer === newest.layer)
      newest.attach(nil)
      #expect(replacement.superlayer === expanded.layer)
      expanded.attach(nil)
      #expect(replacement.superlayer === inline.layer)
    }

    @Test func replacingAnExpandedViewKeepsTheOriginalReturnPath() {
      let replacement = SampleView.Surface(frame: root.bounds)
      root.addSubview(replacement)
      replacement.attach(display)
      expanded.attach(nil)
      #expect(display.superlayer === replacement.layer)
      replacement.attach(nil)
      #expect(display.superlayer === inline.layer)
      inline.layoutIfNeeded()
      #expect(display.frame == inline.bounds)
    }

    @Test func oldHostCannotDisplaceANewerPictureOrOwner() {
      let replacement = AVSampleBufferDisplayLayer()
      inline.attach(replacement)
      expanded.attach(nil)
      #expect(display.superlayer == nil)
      #expect(replacement.superlayer === inline.layer)

      expanded.attach(replacement)
      let newest = SampleView.Surface(frame: root.bounds)
      root.addSubview(newest)
      newest.attach(replacement)
      expanded.attach(nil)
      inline.attach(replacement)
      #expect(replacement.superlayer === newest.layer)
    }
  }
#endif
