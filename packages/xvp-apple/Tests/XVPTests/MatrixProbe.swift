import AVFoundation

@testable import XVP

#if DEBUG
  /// Samples accepted by XVP's renderers, before device mute or display composition.
  /// Keep scalar measurements only. Retaining surfaces would stall the decoder pool.
  @MainActor
  final class MatrixProbe {
    private(set) var firstVideo: Double?
    private(set) var firstAudio: Double?
    private(set) var firstAudioEnd: Double?
    private(set) var firstVideoEnd: Double?
    private(set) var firstSignal: Double?
    private(set) var audioEnd = 0.0
    private(set) var maximumAudioOverlap = 0.0
    private(set) var maximumAudioGap = 0.0
    // At most 32 entries. Associate the burned-in cells with actual sample PTS.
    private(set) var stampTimes: [Int: Double] = [:]
    private(set) var videoSpan = 0.0
    private(set) var audioSpan = 0.0
    private(set) var pcmSeconds = 0.0
    private(set) var signalSeconds = 0.0
    private(set) var peak: UInt16 = 0
    private(set) var firstStamp: Int?
    private(set) var maxStamp = 0
    private(set) var orderedStamps = true
    private(set) var changed = false
    private(set) var usedVideoToolbox = false
    private var usedCPU = false
    private var reference: [UInt8] = []
    private(set) var unreadable = false

    // Opt in only for the offline comparison runner. Never retain a pixel
    // buffer or an audio pointer past its submission callback.
    struct Capture: Encodable {
      var pictures: [[UInt8]] = []
      var width = 0
      var height = 0
      var step = 0
      var rate = 0
      var channels = 0
      var left: [Int16] = []
    }

    private(set) var capture: Capture?

    init(captureReference: Bool = false) {
      if captureReference { capture = Capture() }
    }

    // Release the two partially published responses only after both
    // tracks have actually yielded useful data to the headless reader.
    private var released = false
    func accept(_ item: sending XVPDecodedSample) -> Bool {
      switch item {
      case .video(let frame, let hardware): record(frame, hardware: hardware)
      case .audio(let sound): record(sound, hardware: false)
      }
      guard !released && signalSeconds > 0.6 && videoSpan > 0.6 && changed else { return false }
      released = true
      return true
    }

    func observe(_ player: XVPPlayer) {
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        self.record(sample, hardware: output.progress.usesVideoToolbox)
      }
    }

    var summary: String {
      var fields: [String] = []
      if let firstStamp {
        let decoder = usedVideoToolbox ? (usedCPU ? "VideoToolbox+CPU" : "VideoToolbox") : "CPU"
        fields.append("\(decoder) video span \(videoSpan), stamps \(firstStamp)...\(maxStamp)")
      }
      if pcmSeconds > 0 {
        fields.append("audio span \(audioSpan), PCM \(pcmSeconds)s, peak \(peak)")
      }
      return fields.joined(separator: ", ")
    }

    private func record(_ sample: CMSampleBuffer, hardware: Bool) {
      let pts = sample.presentationTimeStamp.seconds
      guard pts.isFinite else {
        unreadable = true
        return
      }
      if let image = sample.imageBuffer {
        usedVideoToolbox = usedVideoToolbox || hardware
        usedCPU = usedCPU || !hardware
        guard let stamp = picture(image) else {
          unreadable = true
          return
        }
        if firstVideo == nil {
          firstVideo = pts
          firstVideoEnd = pts + sample.duration.seconds
          firstStamp = stamp
        }
        // A single bright or corrupted cell could otherwise look like
        // progress. Permit the initial picture to start partway into a cell.
        if let firstVideo, let firstStamp {
          let elapsed = pts - firstVideo
          if stamp < maxStamp || abs(Double(stamp - firstStamp) / 4 - elapsed) > 0.35 {
            orderedStamps = false
          }
        }
        if stampTimes[stamp] == nil { stampTimes[stamp] = pts }
        maxStamp = max(maxStamp, stamp)
        videoSpan = max(videoSpan, pts - (firstVideo ?? pts))
      } else {
        guard let description = sample.formatDescription,
          let stream = CMAudioFormatDescriptionGetStreamBasicDescription(description)?.pointee,
          stream.mFormatID == kAudioFormatLinearPCM, stream.mBitsPerChannel == 16,
          stream.mFormatFlags & kAudioFormatFlagIsSignedInteger != 0, stream.mSampleRate > 0,
          let signal = try? sample.withAudioBufferList(body: { list, _ -> (UInt16, Double)? in
            guard list.count == 1, let bytes = list[0].mData,
              Int(list[0].mDataByteSize) == sample.numSamples * Int(stream.mBytesPerFrame)
            else { return nil }
            let pcm = UnsafeBufferPointer(
              start: bytes.assumingMemoryBound(to: Int16.self),
              count: Int(list[0].mDataByteSize) / 2)
            if capture != nil {
              let channels = Int(stream.mChannelsPerFrame)
              guard channels > 0, Int(stream.mBytesPerFrame) == channels * 2,
                stream.mSampleRate <= 192_000
              else { return nil }
              capture?.rate = Int(stream.mSampleRate)
              capture?.channels = channels
              let remaining = Int(stream.mSampleRate * 0.6) - (capture?.left.count ?? 0)
              if remaining > 0 {
                let count = min(remaining, sample.numSamples)
                capture?.left.append(contentsOf: (0..<count).map { pcm[$0 * channels] })
              }
            }
            var peak: UInt16 = 0
            var audible = 0
            for value in pcm {
              peak = max(peak, value.magnitude)
              if value.magnitude > 32 { audible += 1 }
            }
            guard !pcm.isEmpty else { return nil }
            return (peak, Double(audible) / Double(pcm.count))
          })
        else {
          unreadable = true
          return
        }
        let duration = Double(sample.numSamples) / stream.mSampleRate
        if firstAudio == nil {
          firstAudio = pts
          firstAudioEnd = pts + duration
        } else {
          maximumAudioOverlap = max(maximumAudioOverlap, audioEnd - pts)
          maximumAudioGap = max(maximumAudioGap, pts - audioEnd)
        }
        if firstSignal == nil && signal.0 > 32 { firstSignal = pts }
        signalSeconds += duration * signal.1
        audioEnd = max(audioEnd, pts + duration)
        audioSpan = max(audioSpan, pts - (firstAudio ?? pts))
        pcmSeconds += duration
        peak = max(peak, signal.0)
      }
    }

    // The encoder can quantize one block of a white marker below the
    // threshold. Average a grid inside each cell, avoiding its boundaries.
    static func timecode(width: Int, height: Int, brightness: (Int, Int) -> UInt8) -> Int {
      var stamp = 0
      for bit in 0..<5 {
        var total = 0
        for row in 1...4 {
          for column in 1...4 {
            total += Int(brightness((5 * bit + column) * width / 100, row * height / 50))
          }
        }
        // On the H.263 and Microsoft MPEG-4 sources a full sequential
        // decode measures dark cells below 10 and light cells above 103
        // in full-range gray. Limited-range luma raises the black floor.
        if total > 96 * 16 { stamp |= 1 << bit }
      }
      return stamp
    }

    func picture(_ image: CVPixelBuffer) -> Int? {
      let step: Int
      switch CVPixelBufferGetPixelFormatType(image) {
      case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange:
        step = 1
      case kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarFullRange:
        step = 2
      case kCVPixelFormatType_32BGRA: step = 4
      default: return nil
      }
      guard CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess else { return nil }
      defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
      let width = CVPixelBufferGetWidth(image)
      let height = CVPixelBufferGetHeight(image)
      let stride =
        step == 4
        ? CVPixelBufferGetBytesPerRow(image) : CVPixelBufferGetBytesPerRowOfPlane(image, 0)
      let base =
        step == 4
        ? CVPixelBufferGetBaseAddress(image) : CVPixelBufferGetBaseAddressOfPlane(image, 0)
      guard let base, width > 0, height > 0, stride >= width * step else { return nil }
      // The green byte in BGRA and the high byte in P010 are both at offset one.
      func brightness(_ x: Int, _ y: Int) -> UInt8 {
        base.load(fromByteOffset: y * stride + x * step + (step == 1 ? 0 : 1), as: UInt8.self)
      }
      if let count = capture?.pictures.count, count < 3 {
        capture?.width = width
        capture?.height = height
        capture?.step = step
        let pixels = (0..<192).map { i in
          brightness((i % 16 * 2 + 1) * width / 32, (i / 16 * 2 + 1) * height / 24)
        }
        capture?.pictures.append(pixels)
      }
      // The lab burns five little-endian 250 ms cells into the upper left corner.
      let stamp = Self.timecode(width: width, height: height, brightness: brightness)
      // Unstamped streams still need evidence of changing picture content.
      if !changed {
        let pixels = (0..<32).map { i in
          brightness((i % 8 * 2 + 1) * width / 16, (i / 8 * 2 + 1) * height / 8)
        }
        if reference.isEmpty { reference = pixels }
        changed = zip(reference, pixels).contains { abs(Int($0) - Int($1)) > 16 }
      }
      return stamp
    }
  }
#endif
