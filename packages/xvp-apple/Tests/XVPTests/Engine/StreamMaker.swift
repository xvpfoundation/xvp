import AVFoundation
import CoreVideo
import UniformTypeIdentifiers

/// Makes small HLS streams with Apple's encoders, so that no media has to be in git.
///
/// The gray level of each picture says when it belongs on the screen, which lets a test
/// read the position from the picture itself.
struct StreamMaker: Sendable {
  var duration = 12.0
  var segment = 2.0
  var sizes = [CGSize(width: 320, height: 180)]
  var frameRate: Int32 = 24
  var codec = AVVideoCodecType.h264
  var hasSound = true
  var soundRate = 48_000.0
  /// The sound of a film can go on after its pictures.
  var soundDuration: Double?
  /// A film in QuickTime can also have plain samples, which take much more room.
  var packsSound = true
  /// How long the first picture is behind the first sound.
  var delay = 0.0

  /// The files of a stream by their paths.
  typealias Files = [String: Data]

  /// Gray level of the picture at a time. It rises by one step four times a second.
  static func level(at time: Double) -> UInt8 { UInt8(40 + Int(time * 4) % 160) }

  /// The names of the kinds of streams that a test asked for, with what they became.
  private static let cache = Cache()
  private actor Cache {
    private var made: [String: Task<Files, any Error>] = [:]
    func files(_ maker: StreamMaker) async throws -> Files {
      let key = "\(maker)"
      let task = made[key] ?? Task { try await maker.make() }
      made[key] = task
      return try await task.value
    }
  }

  /// Make the stream, or take the one that an earlier test made.
  func files() async throws -> Files { try await Self.cache.files(self) }

  private func make() async throws -> Files {
    var files: Files = [:]
    var main = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n"
    let sound = hasSound ? ",mp4a.40.2" : ""
    if hasSound {
      main +=
        "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Tone\",LANGUAGE=\"en\",DEFAULT=YES,"
        + "AUTOSELECT=YES,URI=\"sound/index.m3u8\"\n"
      files.merge(try await track("sound", nil, bitrate: 64_000)) { $1 }
    }
    for (index, size) in sizes.enumerated() {
      let bitrate = Int(size.width * size.height * 4) + 100_000
      let name = "v\(index)"
      files.merge(try await track(name, size, bitrate: bitrate)) { $1 }
      let codecs = codec == .hevc ? "hvc1.1.6.L93.B0" : "avc1.640028"
      main +=
        "#EXT-X-STREAM-INF:BANDWIDTH=\(bitrate * 2),CODECS=\"\(codecs)\(sound)\","
        + "RESOLUTION=\(Int(size.width))x\(Int(size.height))"
        + (hasSound ? ",AUDIO=\"a\"" : "") + "\n\(name)/index.m3u8\n"
    }
    files["index.m3u8"] = Data(main.utf8)
    return files
  }

  /// One rendition: a picture of a size, or sound.
  private func track(_ name: String, _ size: CGSize?, bitrate: Int) async throws -> Files {
    let writer = AVAssetWriter(contentType: .mpeg4Movie)
    writer.outputFileTypeProfile = .mpeg4AppleHLS
    writer.preferredOutputSegmentInterval = CMTime(seconds: segment, preferredTimescale: 600)
    writer.initialSegmentStartTime = .zero
    let collector = Collector()
    writer.delegate = collector
    let input: AVAssetWriterInput
    if let size {
      input = AVAssetWriterInput(
        mediaType: .video,
        outputSettings: [
          AVVideoCodecKey: codec, AVVideoWidthKey: size.width, AVVideoHeightKey: size.height,
          AVVideoCompressionPropertiesKey: [
            AVVideoAverageBitRateKey: bitrate,
            AVVideoMaxKeyFrameIntervalDurationKey: segment,
          ],
        ])
    } else {
      input = AVAssetWriterInput(
        mediaType: .audio,
        outputSettings: [
          AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: soundRate, AVNumberOfChannelsKey: 2,
          AVEncoderBitRateKey: bitrate,
        ])
    }
    input.expectsMediaDataInRealTime = false
    writer.add(input)
    let adaptor = size.map { _ in
      AVAssetWriterInputPixelBufferAdaptor(
        assetWriterInput: input, sourcePixelBufferAttributes: nil)
    }
    guard writer.startWriting() else { throw writer.error ?? CocoaError(.fileWriteUnknown) }
    writer.startSession(atSourceTime: .zero)
    let count = size == nil ? Int(duration * soundRate / 1024) : Int(duration * Double(frameRate))
    for index in 0..<count {
      while !input.isReadyForMoreMediaData { try await Task.sleep(for: .milliseconds(1)) }
      if let size, let adaptor {
        guard try append(index, size, to: adaptor) else {
          throw writer.error ?? CocoaError(.fileWriteUnknown)
        }
      } else if !input.append(try tone(index * 1024)) {
        throw writer.error ?? CocoaError(.fileWriteUnknown)
      }
    }
    input.markAsFinished()
    await writer.finishWriting()
    if writer.status != .completed { throw writer.error ?? CocoaError(.fileWriteUnknown) }
    return collector.files(name).mapValues { file in
      let missing = Int(Double(bitrate) * segment / 8) - file.count
      // A gray picture is tiny, and nobody can measure a network with it. Playlists and
      // headers are text or have no media.
      guard let size, size.width > 0, file.range(of: Data("mdat".utf8)) != nil, missing > 8 else {
        return file
      }
      let box = withUnsafeBytes(of: UInt32(missing).bigEndian) { Data($0) } + Data("free".utf8)
      return file + box + Data(count: missing - 8)
    }
  }

  /// One file with the same pictures, and with a sound for each of the languages.
  func film(sounds: [String] = ["eng"], to url: URL) async throws {
    let writer = try AVAssetWriter(url: url, fileType: packsSound ? .mp4 : .mov)
    let size = sizes[0]
    let video = AVAssetWriterInput(
      mediaType: .video,
      outputSettings: [
        AVVideoCodecKey: codec, AVVideoWidthKey: size.width, AVVideoHeightKey: size.height,
        AVVideoCompressionPropertiesKey: [AVVideoMaxKeyFrameIntervalDurationKey: segment],
      ])
    let adaptor = AVAssetWriterInputPixelBufferAdaptor(
      assetWriterInput: video, sourcePixelBufferAttributes: nil)
    let audio = sounds.map { language in
      let packed: [String: Any] = [
        AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: soundRate, AVNumberOfChannelsKey: 2,
        AVEncoderBitRateKey: 64_000,
      ]
      let plain: [String: Any] = [
        AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: soundRate, AVNumberOfChannelsKey: 2,
        AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true, AVLinearPCMIsBigEndianKey: false,
        AVLinearPCMIsNonInterleaved: false,
      ]
      let input = AVAssetWriterInput(
        mediaType: .audio, outputSettings: packsSound ? packed : plain)
      input.languageCode = language
      return input
    }
    for input in [video] + audio {
      input.expectsMediaDataInRealTime = false
      writer.add(input)
    }
    guard writer.startWriting() else { throw writer.error ?? CocoaError(.fileWriteUnknown) }
    writer.startSession(atSourceTime: .zero)
    // The writer decides which input it wants next.
    var rest = [(video, Int(duration * Double(frameRate)))]
    rest += audio.map { ($0, Int((soundDuration ?? duration) * soundRate / 1024)) }
    var done = [Int](repeating: 0, count: rest.count)
    while done.indices.contains(where: { done[$0] <= rest[$0].1 }) {
      for (index, (input, count)) in rest.enumerated() where done[index] <= count {
        while input.isReadyForMoreMediaData, done[index] < count {
          let isWritten =
            input === video
            ? try append(done[index], size, to: adaptor)
            : input.append(try tone(done[index] * 1024))
          guard isWritten else { throw writer.error ?? CocoaError(.fileWriteUnknown) }
          done[index] += 1
        }
        if done[index] == count {
          input.markAsFinished()
          done[index] += 1
        }
      }
      try await Task.sleep(for: .milliseconds(1))
    }
    await writer.finishWriting()
    if writer.status != .completed { throw writer.error ?? CocoaError(.fileWriteUnknown) }
  }

  private func append(
    _ index: Int, _ size: CGSize, to adaptor: AVAssetWriterInputPixelBufferAdaptor
  ) throws -> Bool {
    let time =
      CMTime(value: CMTimeValue(index), timescale: frameRate)
      + CMTime(seconds: delay, preferredTimescale: 90_000)
    return adaptor.append(
      try Self.picture(size, Self.level(at: time.seconds)), withPresentationTime: time)
  }

  private static func picture(_ size: CGSize, _ level: UInt8) throws -> CVPixelBuffer {
    var buffer: CVPixelBuffer?
    CVPixelBufferCreate(
      nil, Int(size.width), Int(size.height), kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
      [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &buffer)
    guard let buffer else { throw CocoaError(.coderInvalidValue) }
    CVPixelBufferLockBaseAddress(buffer, [])
    defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
    for (plane, value) in [(0, Int32(level)), (1, 128)] {
      memset(
        CVPixelBufferGetBaseAddressOfPlane(buffer, plane), value,
        CVPixelBufferGetBytesPerRowOfPlane(buffer, plane)
          * CVPixelBufferGetHeightOfPlane(buffer, plane))
    }
    return buffer
  }

  /// A quiet tone of 1024 frames.
  private func tone(_ start: Int) throws -> CMSampleBuffer {
    guard
      let format = AVAudioFormat(
        commonFormat: .pcmFormatInt16, sampleRate: soundRate, channels: 2, interleaved: true),
      let pcm = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 1024),
      let samples = pcm.int16ChannelData?[0]
    else { throw CocoaError(.coderInvalidValue) }
    pcm.frameLength = 1024
    for index in 0..<1024 {
      let value = Int16(1000 * sin(Double(start + index) * 2 * .pi * 440 / soundRate))
      samples[2 * index] = value
      samples[2 * index + 1] = value
    }
    var sample: CMSampleBuffer?
    var timing = CMSampleTimingInfo(
      duration: CMTime(value: 1, timescale: CMTimeScale(soundRate)),
      presentationTimeStamp: CMTime(value: CMTimeValue(start), timescale: CMTimeScale(soundRate)),
      decodeTimeStamp: .invalid)
    CMSampleBufferCreate(
      allocator: nil, dataBuffer: nil, dataReady: false, makeDataReadyCallback: nil, refcon: nil,
      formatDescription: format.formatDescription, sampleCount: 1024, sampleTimingEntryCount: 1,
      sampleTimingArray: &timing, sampleSizeEntryCount: 0, sampleSizeArray: nil,
      sampleBufferOut: &sample)
    guard let sample else { throw CocoaError(.coderInvalidValue) }
    CMSampleBufferSetDataBufferFromAudioBufferList(
      sample, blockBufferAllocator: nil, blockBufferMemoryAllocator: nil, flags: 0,
      bufferList: pcm.audioBufferList)
    return sample
  }

  /// Keeps the segments that the writer makes, in order.
  private final class Collector: NSObject, AVAssetWriterDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private var header = Data()
    private var segments: [(data: Data, duration: Double)] = []

    func assetWriter(
      _ writer: AVAssetWriter, didOutputSegmentData data: Data,
      segmentType: AVAssetSegmentType, segmentReport: AVAssetSegmentReport?
    ) {
      lock.withLock {
        if segmentType == .initialization {
          header = data
        } else {
          let length = segmentReport?.trackReports.first?.duration.seconds ?? 0
          segments.append((data, length))
        }
      }
    }

    func files(_ name: String) -> Files {
      lock.withLock {
        var files: Files = ["\(name)/init.mp4": header]
        let longest = segments.map(\.duration).max() ?? 1
        var list =
          "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:\(Int(longest.rounded(.up)))\n"
          + "#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MAP:URI=\"init.mp4\"\n"
        for (index, segment) in segments.enumerated() {
          files["\(name)/\(index).m4s"] = segment.data
          list += "#EXTINF:\(segment.duration),\n\(index).m4s\n"
        }
        files["\(name)/index.m3u8"] = Data((list + "#EXT-X-ENDLIST\n").utf8)
        return files
      }
    }
  }
}

extension MediaServer {
  /// Serve the files of a stream. `change` can spoil an answer.
  convenience init(
    _ files: StreamMaker.Files,
    change: @escaping @Sendable (Request, Response) async -> Response = { $1 }
  ) async throws {
    try await self.init { request in
      let path = String(request.path.dropFirst().prefix { $0 != "?" })
      guard let data = files[path] else { return .status(404) }
      let type = path.hasSuffix("m3u8") ? "application/vnd.apple.mpegurl" : "video/mp4"
      return await change(request, .file(data, for: request, type: type))
    }
  }
}
