#if os(macOS) || os(tvOS)
  import CoreVideo
  import IOSurface
  import XVPBridge

  /// Track extra pictures across ready signals and seeks without owning a
  /// decoder surface. A flush ends a run of backpressure but other consumers
  /// may still hold its pixel buffers. Conversely, a renderer can drop every
  /// submitted buffer without ever requesting more.
  struct MacPictureReserve {
    private struct Charge {
      weak var pixels: CVPixelBuffer?
      let bytes: UInt64
    }

    private var charges: [Charge] = []
    private(set) var count: UInt32 = 0
    private(set) var used: UInt64 = 0
    var outstanding: Int { charges.count { $0.pixels != nil } }
    var heldBytes: UInt64 { charges.reduce(0) { $0 + ($1.pixels == nil ? 0 : $1.bytes) } }

    mutating func endBackpressure() {
      count = 0
      used = 0
    }

    mutating func admit(_ pixels: CVPixelBuffer, duration: Double, lead: Double) -> Bool {
      let surface = CVPixelBufferGetIOSurface(pixels)?.takeUnretainedValue()
      let allocation = surface.map { IOSurfaceGetAllocSize($0) } ?? 0
      guard let bytes = UInt64(exactly: max(allocation, CVPixelBufferGetDataSize(pixels))) else {
        return false
      }
      charges.removeAll { $0.pixels == nil }
      let held = charges.reduce(UInt64(0)) { $0 + $1.bytes }
      guard
        xvp_apple_v1_picture_reserve(
          count, used, UInt32(charges.count), held, bytes, duration, lead) != 0
      else { return false }
      charges.append(Charge(pixels: pixels, bytes: bytes))
      count += 1
      used += bytes
      return true
    }
  }
#endif
