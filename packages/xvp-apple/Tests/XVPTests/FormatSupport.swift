#if DEBUG
  import AVFoundation
  import CoreImage
  import MediaToolbox
  import Testing
  import VideoToolbox

  @testable import XVP

  /// Looks for the 1 kHz tone in the sound a player puts out.
  /// A window counts when it is louder than -60 dBFS and at least half of
  /// its energy sits at 1 kHz. Five windows make the tone heard.
  final class ToneDetector: @unchecked Sendable {
    private let lock = NSLock()
    private var window: [Float] = []
    private var count = 0

    var heard: Int { lock.withLock { count } }

    func add(_ samples: some Sequence<Float>, rate: Double) {
      guard rate > 0 else { return }
      lock.withLock {
        for sample in samples where count < 5 {
          window.append(sample)
          guard window.count == 2048 else { continue }
          if Self.carriesTone(window, rate: rate) { count += 1 }
          window.removeAll(keepingCapacity: true)
        }
      }
    }

    /// Read the first channel of linear PCM in any common layout.
    func add(_ list: UnsafeMutableAudioBufferListPointer, format: AudioStreamBasicDescription) {
      guard format.mFormatID == kAudioFormatLinearPCM, let first = list.first,
        let bytes = first.mData
      else { return }
      let planar = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0
      let step = planar ? 1 : Int(format.mChannelsPerFrame)
      let width = Int(format.mBitsPerChannel) / 8
      guard step > 0, width > 0 else { return }
      let frames = Int(first.mDataByteSize) / (width * step)
      let float = format.mFormatFlags & kAudioFormatFlagIsFloat != 0
      let samples = (0..<frames).lazy.map { frame -> Float in
        let offset = frame * step * width
        switch (float, width) {
        case (true, 4): return bytes.loadUnaligned(fromByteOffset: offset, as: Float.self)
        case (true, 8): return Float(bytes.loadUnaligned(fromByteOffset: offset, as: Double.self))
        case (false, 2):
          return Float(bytes.loadUnaligned(fromByteOffset: offset, as: Int16.self)) / 32768
        case (false, 4):
          return Float(bytes.loadUnaligned(fromByteOffset: offset, as: Int32.self)) / 2_147_483_648
        default: return 0
        }
      }
      add(samples, rate: format.mSampleRate)
    }

    static func carriesTone(_ samples: [Float], rate: Double) -> Bool {
      let step = 2 * Double.pi * 1000 / rate
      var real = 0.0
      var imaginary = 0.0
      var energy = 0.0
      for (index, sample) in samples.enumerated() {
        let value = Double(sample)
        real += value * cos(step * Double(index))
        imaginary -= value * sin(step * Double(index))
        energy += value * value
      }
      let count = Double(samples.count)
      guard energy / count > 1e-6 else { return false }
      return 2 * (real * real + imaginary * imaginary) / (count * energy) > 0.5
    }
  }

  /// Listens to samples on their way to the speakers. It decodes what is still compressed.
  final class SoundReader: @unchecked Sendable {
    private let detector: ToneDetector
    private let lock = NSLock()
    private var converter: AudioConverterRef?
    private var source: CMAudioFormatDescription?

    deinit { converter.map { _ = AudioConverterDispose($0) } }

    init(_ detector: ToneDetector) { self.detector = detector }

    func add(_ sample: CMSampleBuffer) {
      guard let description = sample.formatDescription,
        let kind = description.audioStreamBasicDescription
      else { return }
      if kind.mFormatID == kAudioFormatLinearPCM {
        try? sample.withAudioBufferList { list, _ in detector.add(list, format: kind) }
      } else {
        lock.withLock { decode(sample, description) }
      }
    }

    /// Where each packet is. Packets of one size often come without a list.
    private static func packets(of sample: CMSampleBuffer) -> [AudioStreamPacketDescription]? {
      var size = 0
      CMSampleBufferGetAudioStreamPacketDescriptions(
        sample, allocatedSize: 0, packetDescriptionsOut: nil,
        packetDescriptionsSizeNeededOut: &size)
      let count = size / MemoryLayout<AudioStreamPacketDescription>.size
      if count > 0 {
        var packets = [AudioStreamPacketDescription](repeating: .init(), count: count)
        let status = CMSampleBufferGetAudioStreamPacketDescriptions(
          sample, allocatedSize: size, packetDescriptionsOut: &packets,
          packetDescriptionsSizeNeededOut: nil)
        return status == noErr ? packets : nil
      }
      var offset: Int64 = 0
      return (0..<sample.numSamples).map { index in
        let size = CMSampleBufferGetSampleSize(sample, at: index)
        defer { offset += Int64(size) }
        return AudioStreamPacketDescription(
          mStartOffset: offset, mVariableFramesInPacket: 0, mDataByteSize: UInt32(size))
      }
    }

    private func decode(_ sample: CMSampleBuffer, _ description: CMAudioFormatDescription) {
      guard let block = sample.dataBuffer, let bytes = try? block.dataBytes(),
        let packets = Self.packets(of: sample), !packets.isEmpty,
        var kind = description.audioStreamBasicDescription
      else { return }
      let frame = 4 * kind.mChannelsPerFrame
      var plain = AudioStreamBasicDescription(
        mSampleRate: kind.mSampleRate, mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked, mBytesPerPacket: frame,
        mFramesPerPacket: 1, mBytesPerFrame: frame, mChannelsPerFrame: kind.mChannelsPerFrame,
        mBitsPerChannel: 32, mReserved: 0)
      if source != description {
        converter.map { _ = AudioConverterDispose($0) }
        converter = nil
        source = description
        let cookie = description.magicCookie
        if kind.mFramesPerPacket == 0, let cookie {
          // FLAC has the length in each packet. A converter wants the usual one, which the
          // system's output looks up like this.
          var size = UInt32(MemoryLayout.size(ofValue: kind))
          _ = cookie.withUnsafeBytes {
            AudioFormatGetProperty(
              kAudioFormatProperty_FormatInfo, UInt32($0.count), $0.baseAddress, &size, &kind)
          }
        }
        AudioConverterNew(&kind, &plain, &converter)
        if let converter, let cookie {
          _ = cookie.withUnsafeBytes {
            AudioConverterSetProperty(
              converter, kAudioConverterDecompressionMagicCookie, UInt32($0.count), $0.baseAddress!)
          }
        }
      }
      guard let converter else { return }
      var input = Input(bytes: bytes, packets: packets, channels: kind.mChannelsPerFrame)
      defer { input.free() }
      let channels = Int(kind.mChannelsPerFrame)
      let room = 8192
      let samples = UnsafeMutableBufferPointer<Float>.allocate(capacity: room * channels)
      defer { samples.deallocate() }
      while true {
        var frames = UInt32(room)
        var list = AudioBufferList(
          mNumberBuffers: 1,
          mBuffers: AudioBuffer(
            mNumberChannels: kind.mChannelsPerFrame,
            mDataByteSize: UInt32(samples.count * MemoryLayout<Float>.size),
            mData: samples.baseAddress))
        AudioConverterFillComplexBuffer(converter, Input.next, &input, &frames, &list, nil)
        guard frames > 0 else { return }
        detector.add(
          stride(from: 0, to: Int(frames) * channels, by: channels).lazy.map { samples[$0] },
          rate: kind.mSampleRate)
      }
    }

    /// Gives a converter one packet after the other.
    private struct Input {
      static let nothingYet: OSStatus = 1
      let bytes: UnsafeMutableRawBufferPointer
      let packets: UnsafeMutableBufferPointer<AudioStreamPacketDescription>
      let channels: UInt32
      var position = 0
      var current = UnsafeMutablePointer<AudioStreamPacketDescription>.allocate(capacity: 1)

      init(bytes: Data, packets: [AudioStreamPacketDescription], channels: UInt32) {
        self.bytes = .allocate(byteCount: bytes.count, alignment: 16)
        self.bytes.copyBytes(from: bytes)
        self.packets = .allocate(capacity: packets.count)
        _ = self.packets.initialize(from: packets)
        self.channels = channels
      }

      func free() {
        bytes.deallocate()
        packets.deallocate()
        current.deallocate()
      }

      static let next: AudioConverterComplexInputDataProc = { _, count, list, descriptions, data in
        let input = data!.assumingMemoryBound(to: Input.self)
        guard input.pointee.position < input.pointee.packets.count else {
          count.pointee = 0
          return nothingYet
        }
        let packet = input.pointee.packets[input.pointee.position]
        input.pointee.position += 1
        input.pointee.current.initialize(
          to: .init(
            mStartOffset: 0, mVariableFramesInPacket: packet.mVariableFramesInPacket,
            mDataByteSize: packet.mDataByteSize))
        list.pointee.mBuffers = AudioBuffer(
          mNumberChannels: input.pointee.channels, mDataByteSize: packet.mDataByteSize,
          mData: input.pointee.bytes.baseAddress! + Int(packet.mStartOffset))
        descriptions?.pointee = input.pointee.current
        count.pointee = 1
        return noErr
      }
    }
  }

  /// Hears what AVPlayer sends to the speakers.
  enum SpeakerTap {
    final class Listener {
      let detector: ToneDetector
      var format = AudioStreamBasicDescription()
      init(_ detector: ToneDetector) { self.detector = detector }
    }

    /// The item must be ready, so that its tracks are known.
    @MainActor
    static func install(on item: AVPlayerItem, detector: ToneDetector) -> Bool {
      let tracks = item.tracks.compactMap(\.assetTrack)
      guard let track = tracks.first(where: { $0.mediaType == .audio }) else { return false }
      var callbacks = MTAudioProcessingTapCallbacks(
        version: kMTAudioProcessingTapCallbacksVersion_0,
        clientInfo: Unmanaged.passRetained(Listener(detector)).toOpaque(),
        init: { _, info, storage in storage.pointee = info },
        finalize: { tap in
          Unmanaged<Listener>.fromOpaque(MTAudioProcessingTapGetStorage(tap)).release()
        },
        prepare: { tap, _, format in
          let listener = Unmanaged<Listener>.fromOpaque(MTAudioProcessingTapGetStorage(tap))
          listener.takeUnretainedValue().format = format.pointee
        },
        unprepare: nil,
        process: { tap, frames, _, buffers, framesOut, flagsOut in
          guard
            MTAudioProcessingTapGetSourceAudio(tap, frames, buffers, flagsOut, nil, framesOut)
              == noErr
          else { return }
          let listener = Unmanaged<Listener>.fromOpaque(MTAudioProcessingTapGetStorage(tap))
            .takeUnretainedValue()
          listener.detector.add(
            UnsafeMutableAudioBufferListPointer(buffers), format: listener.format)
        })
      var tap: MTAudioProcessingTap?
      guard
        MTAudioProcessingTapCreate(
          kCFAllocatorDefault, &callbacks, kMTAudioProcessingTapCreationFlag_PostEffects, &tap)
          == noErr, let tap
      else { return false }
      let parameters = AVMutableAudioMixInputParameters(track: track)
      parameters.audioTapProcessor = tap
      let mix = AVMutableAudioMix()
      mix.inputParameters = [parameters]
      item.audioMix = mix
      return true
    }
  }

  /// Follows the red, then green, then blue block in the upper left quarter.
  @MainActor
  final class BlockWatcher {
    private let context = CIContext(options: [.workingColorSpace: NSNull()])
    private(set) var stage = 0

    func look(_ image: CVPixelBuffer) {
      guard stage < 3 else { return }
      var picture = CIImage(cvPixelBuffer: image)
      if picture.extent.isEmpty {
        // Core Image cannot read the packed pictures that ProRes comes in.
        var unpacked: CGImage?
        VTCreateCGImageFromCVPixelBuffer(image, options: nil, imageOut: &unpacked)
        guard let unpacked else { return }
        picture = CIImage(cgImage: unpacked)
      }
      // The middle of the block. Core Image counts rows from the bottom.
      let point = CGRect(
        x: picture.extent.midX / 2, y: picture.extent.height * 3 / 4, width: 1, height: 1)
      var pixel = [UInt8](repeating: 0, count: 4)
      context.render(
        picture, toBitmap: &pixel, rowBytes: 4, bounds: point, format: .RGBA8,
        colorSpace: CGColorSpace(name: CGColorSpace.sRGB))
      let (red, green, blue) = (pixel[0], pixel[1], pixel[2])
      let seen: Int
      if red > 140 && green < 110 && blue < 110 {
        seen = 0
      } else if green > 140 && red < 110 && blue < 110 {
        seen = 1
      } else if blue > 140 && red < 110 && green < 110 {
        seen = 2
      } else {
        seen = -1
      }
      if seen == stage { stage += 1 }
    }
  }

  // Opt in with a folder of the files that apps/site/formats.bench.mjs makes.
  extension CodecTests {
    private struct Outcome: Encodable {
      let host: String
      let file: String
      let player: String
      let picture: Bool
      let sound: Bool
      let stage: Int
      let heard: Int
      let seconds: Double
      let note: String
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_FORMATS"] != nil))
    func formatSupport() async throws {
      let environment = ProcessInfo.processInfo.environment
      let folder = URL(fileURLWithPath: try #require(environment["XVP_FORMATS"]))
      let names = try #require(environment["XVP_FORMAT_FILES"]).split(separator: ",")
      let encoder = JSONEncoder()
      encoder.outputFormatting = .sortedKeys
      for name in names {
        let file = folder.appending(path: String(name))
        try #require(FileManager.default.isReadableFile(atPath: file.path), "Missing \(name)")
        for result in [
          await watchXVP(file, route: nil), await watchXVP(file, route: .engine),
          await watchStock(file),
        ] {
          print("XVP FORMAT " + String(decoding: try encoder.encode(result), as: UTF8.self))
        }
      }
    }

    /// Poll until both signals arrive. After a failure or the end, allow
    /// what already plays a moment to show itself.
    private func observe(
      _ file: URL, player: String, note: () -> String, stage: () -> Int, heard: () -> Int,
      stopped: () -> Bool
    ) async -> Outcome {
      let start = ContinuousClock.now
      var stoppedAt: ContinuousClock.Instant?
      while start.duration(to: .now) < .seconds(20) {
        if stage() == 3 && heard() == 5 { break }
        if stopped() && stoppedAt == nil { stoppedAt = .now }
        if let stoppedAt, stoppedAt.duration(to: .now) > .milliseconds(1500) { break }
        try? await Task.sleep(for: .milliseconds(20))
      }
      let elapsed = start.duration(to: .now)
      return Outcome(
        host: PlaybackProbe.host, file: file.lastPathComponent, player: player,
        picture: stage() == 3, sound: heard() == 5, stage: stage(), heard: heard(),
        seconds: Double(elapsed.components.seconds)
          + Double(elapsed.components.attoseconds) / 1e18,
        note: note())
    }

    private func watchXVP(_ file: URL, route: PlaybackRoute?) async -> Outcome {
      let player = Player()
      let blocks = BlockWatcher()
      let tone = ToneDetector()
      let frames = AVPlayerItemVideoOutput(pixelBufferAttributes: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA
      ])
      // What XVP hands to the system: the sound of its engine, and all of its reader.
      let sound = SoundReader(tone)
      let observer = UUID()
      Outputs.soundObservers.withLock { $0[observer] = { sample, _ in sound.add(sample) } }
      SoftwareOutput.observeSubmission = { _, sample in
        if let image = sample.imageBuffer { blocks.look(image) } else { sound.add(sample) }
      }
      var theater: Theater?
      defer {
        Outputs.soundObservers.withLock { $0[observer] = nil }
        SoftwareOutput.observeSubmission = nil
        theater?.close()
        player.close()
      }
      var options = PlaybackOptions()
      options.route = route
      options.subtitleLanguages = []
      var failure = ""
      do {
        try await player.open(file, options: options)
        switch player.route?.surface {
        case .samples where player.activeRoute == .engine: theater = try Theater(player)
        default: break
        }
        // AVPlayer. Watch its item as the other player's.
        let item = (player.route as? ClassicRoute)?.player.output.currentItem
        if player.activeRoute == .system, let item {
          item.add(frames)
          if !SpeakerTap.install(on: item, detector: tone) { failure = "no tap " }
        }
        player.play()
      } catch {
        failure = String(describing: error)
      }
      let kind = player.activeRoute
      let result = await observe(
        file, player: route == .engine ? "XVP without FFmpeg" : "XVP",
        note: { failure + (kind.map { "\($0)" } ?? "none") + " \(player.status)" },
        stage: {
          switch kind {
          case .engine:
            if case .samples(let layer) = player.route?.surface,
              let image = layer.sampleBufferRenderer.displayedPixelBuffer()
            {
              blocks.look(image)
            }
          case .system:
            let time = (player.route as? ClassicRoute)?.player.output.currentTime() ?? .zero
            if let image = frames.copyPixelBuffer(forItemTime: time, itemTimeForDisplay: nil) {
              blocks.look(image)
            }
          case .reader, nil: break
          }
          return blocks.stage
        }, heard: { tone.heard },
        stopped: {
          switch player.status {
          case .failed, .ended: true
          default: !failure.isEmpty
          }
        })
      await player.shutdown()
      return result
    }

    private func watchStock(_ file: URL) async -> Outcome {
      let blocks = BlockWatcher()
      let tone = ToneDetector()
      let frames = AVPlayerItemVideoOutput(pixelBufferAttributes: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA
      ])
      let item = AVPlayerItem(url: file)
      let player = AVPlayer(playerItem: item)
      let loading = ContinuousClock.now
      while item.status == .unknown, loading.duration(to: .now) < .seconds(5) {
        try? await Task.sleep(for: .milliseconds(10))
      }
      item.add(frames)
      let tapped = SpeakerTap.install(on: item, detector: tone)
      player.play()
      defer { player.replaceCurrentItem(with: nil) }
      return await observe(
        file, player: "AVPlayer",
        note: {
          (tapped ? "" : "no audio track ")
            + (item.error.map { ($0 as NSError).localizedDescription } ?? "")
        },
        stage: {
          let time = item.currentTime()
          if let image = frames.copyPixelBuffer(forItemTime: time, itemTimeForDisplay: nil) {
            blocks.look(image)
          }
          return blocks.stage
        }, heard: { tone.heard },
        stopped: {
          item.status == .failed || player.error != nil
            || (item.duration.isNumeric && item.currentTime() >= item.duration)
        })
    }
  }

  @Test func toneDetectorAcceptsOnlyTheTone() {
    let tone = (0..<2048).map { Float(sin(2 * Double.pi * 1000 * Double($0) / 48000)) * 0.1 }
    let other = (0..<2048).map { Float(sin(2 * Double.pi * 440 * Double($0) / 48000)) * 0.1 }
    #expect(ToneDetector.carriesTone(tone, rate: 48000))
    #expect(!ToneDetector.carriesTone(other, rate: 48000))
    #expect(!ToneDetector.carriesTone(tone.map { $0 / 1000 }, rate: 48000))
  }
#endif
