import CoreImage
import Metal

/// Choose an eye before projecting an equirectangular image.
public struct XVPProjection: Sendable {
  /// Which part of a picture to use. A video for two eyes has both of them in one picture.
  public enum Region: Sendable {
    /// All of it.
    case full
    /// The left half.
    case left
    /// The right half.
    case right
    /// The upper half.
    case top
    /// The lower half.
    case bottom

    fileprivate var bounds: SIMD4<Float> {
      switch self {
      case .full: [0, 0, 1, 1]
      case .left: [0, 0, 0.5, 1]
      case .right: [0.5, 0, 0.5, 1]
      case .top: [0, 0, 1, 0.5]
      case .bottom: [0, 0.5, 1, 0.5]
      }
    }
  }

  fileprivate let region: Region
  fileprivate let angles: SIMD3<Float>

  public init(region: Region = .full) {
    self.region = region
    angles = .zero
  }

  /// Angles and horizontal field of view are in degrees.
  public init?(region: Region = .full, yaw: Float, pitch: Float, fieldOfView: Float) {
    guard abs(yaw) <= 180, abs(pitch) <= 90, (10...150).contains(fieldOfView) else {
      return nil
    }
    self.region = region
    let radians = Float.pi / 180
    angles = [yaw * radians, pitch * radians, tan(fieldOfView * radians / 2)]
  }
}

extension XVPPlayer {
  /// Replaces the secondary picture output. The view is sampled on the main
  /// actor at the start of each render. Use weak captures for player state.
  public func makeMetalPictureOutput(
    _ renderer: XVPMetalRenderer,
    view: @escaping @MainActor @Sendable () -> XVPProjection = { XVPProjection() }
  ) -> XVPPictureOutput {
    install(
      XVPPictureOutput { input, time in
        await renderer.render(input, time: time, projection: view())
      })
  }
}

/// A reusable sRGB Metal pipeline. Only compile trusted application code.
public final class XVPMetalRenderer: Sendable {
  /// Why ``prepare(width:height:shader:)`` made no renderer. An error in a shader comes from Metal.
  public enum Failure: Error {
    /// A side is not from 1 to 4096 pixels, the area is larger than 4096 × 2304, or the shader is
    /// longer than 16 KiB.
    case invalidSettings
    /// This device has no Metal.
    case unavailable
    /// The compiled code lacks the function that starts the work.
    case missingKernel
  }

  private let queue: any MTLCommandQueue
  private let pipeline: any MTLComputePipelineState
  private let context: CIContext
  private let space: CGColorSpace
  private let width: Int
  private let height: Int

  private init(
    queue: any MTLCommandQueue, pipeline: any MTLComputePipelineState,
    space: CGColorSpace, width: Int, height: Int
  ) {
    self.queue = queue
    self.pipeline = pipeline
    self.space = space
    self.width = width
    self.height = height
    context = CIContext(mtlDevice: queue.device, options: [.cacheIntermediates: false])
  }

  private static func valid(_ width: Int, _ height: Int) -> Bool {
    (1...4096).contains(width) && (1...4096).contains(height) && width * height <= 4096 * 2304
  }

  /// Supply an optional Metal function with signature
  /// `float3 shade(float3 rgb, float2 uv, float seconds)`.
  @concurrent public static func prepare(width: Int, height: Int, shader: String? = nil)
    async throws -> XVPMetalRenderer
  {
    guard valid(width, height), (shader?.utf8.count ?? 0) <= 16384 else {
      throw Failure.invalidSettings
    }
    try Task.checkCancellation()
    guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue(),
      let space = CGColorSpace(name: CGColorSpace.sRGB)
    else { throw Failure.unavailable }
    let source =
      kernel + "\n"
      + (shader ?? "float3 shade(float3 rgb, float2 uv, float seconds) { return rgb; }")
    let library = try await device.makeLibrary(source: source, options: nil)
    try Task.checkCancellation()
    guard let function = library.makeFunction(name: "preview") else {
      throw Failure.missingKernel
    }
    let pipeline = try await device.makeComputePipelineState(function: function)
    try Task.checkCancellation()
    return XVPMetalRenderer(
      queue: queue, pipeline: pipeline, space: space, width: width, height: height)
  }

  private static let kernel = """
    #include <metal_stdlib>
    using namespace metal;
    float3 shade(float3 rgb, float2 uv, float seconds);

    kernel void preview(texture2d<float, access::sample> input [[texture(0)]],
                        texture2d<float, access::write> output [[texture(1)]],
                        constant float4 &view [[buffer(0)]],
                        constant float4 &region [[buffer(1)]],
                        constant float &seconds [[buffer(2)]],
                        uint2 pos [[thread_position_in_grid]]) {
      if (pos.x >= output.get_width() || pos.y >= output.get_height()) return;
      float2 uv = (float2(pos) + 0.5) / float2(output.get_width(), output.get_height());
      uv.y = 1.0 - uv.y;
      if (view.z > 0) {
        float2 p = (uv * 2.0 - 1.0) * view.z;
        float3 ray = normalize(float3(p.x, -p.y / view.w, 1.0));
        float y = ray.y * cos(view.y) + ray.z * sin(view.y);
        float z = ray.z * cos(view.y) - ray.y * sin(view.y);
        float angle = abs(ray.x) + abs(z) > 0.000001 ? atan2(ray.x, z) : 0.0;
        uv = float2(fract(0.5 + (angle + view.x) / (2 * M_PI_F)),
                    0.5 - asin(clamp(y, -1.0f, 1.0f)) / M_PI_F);
      }
      float2 edge = 0.5 / float2(input.get_width(), input.get_height());
      float2 xy = clamp(region.xy + region.zw * uv, region.xy + edge, region.xy + region.zw - edge);
      xy.y = 1.0 - xy.y;
      constexpr sampler linearFilter(coord::normalized, address::clamp_to_edge, filter::linear);
      float3 rgb = input.sample(linearFilter, xy).rgb;
      output.write(float4(shade(rgb, uv, seconds), 1.0), pos);
    }
    """

  private func texture(_ width: Int, _ height: Int) -> (any MTLTexture)? {
    let desc = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .rgba8Unorm, width: width,
      height: height, mipmapped: false)
    desc.usage = [.shaderRead, .shaderWrite, .renderTarget]
    desc.storageMode = .private
    return queue.device.makeTexture(descriptor: desc)
  }

  @concurrent fileprivate func render(_ input: CIImage, time: Double, projection: XVPProjection)
    async -> CGImage?
  {
    let rect = input.extent
    guard !rect.isEmpty, rect.width <= 4096, rect.height <= 4096, rect == rect.integral,
      time.isFinite, Float(time).isFinite
    else { return nil }
    let w = Int(rect.width)
    let h = Int(rect.height)
    var region = projection.region.bounds
    // An odd split would share a column or row between eyes.
    guard Self.valid(w, h), region.z == 1 || w.isMultiple(of: 2),
      region.w == 1 || h.isMultiple(of: 2),
      let src = texture(w, h), let dst = texture(width, height),
      let command = queue.makeCommandBuffer()
    else { return nil }
    context.render(input, to: src, commandBuffer: command, bounds: rect, colorSpace: space)
    guard let encoder = command.makeComputeCommandEncoder() else { return nil }
    encoder.setComputePipelineState(pipeline)
    encoder.setTexture(src, index: 0)
    encoder.setTexture(dst, index: 1)
    var view = SIMD4<Float>(projection.angles, Float(width) / Float(height))
    var seconds = Float(time)
    encoder.setBytes(&view, length: MemoryLayout.size(ofValue: view), index: 0)
    encoder.setBytes(&region, length: MemoryLayout.size(ofValue: region), index: 1)
    encoder.setBytes(&seconds, length: MemoryLayout.size(ofValue: seconds), index: 2)
    let x = pipeline.threadExecutionWidth
    let y = min(8, pipeline.maxTotalThreadsPerThreadgroup / x)
    encoder.dispatchThreadgroups(
      MTLSize(width: (width + x - 1) / x, height: (height + y - 1) / y, depth: 1),
      threadsPerThreadgroup: MTLSize(width: x, height: y, depth: 1))
    encoder.endEncoding()
    let success = await withCheckedContinuation { continuation in
      command.addCompletedHandler { completed in
        continuation.resume(returning: completed.status == .completed)
      }
      command.commit()
    }
    guard success, let image = CIImage(mtlTexture: dst, options: [.colorSpace: space]) else {
      return nil
    }
    return context.createCGImage(
      image, from: image.extent, format: .RGBA8, colorSpace: space, deferred: false)
  }
}
