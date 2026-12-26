// Offline renderer only. The distributed sample has no Metal dependency.
import Foundation
import Metal

struct View {
  var width: UInt32
  var height: UInt32
  var time: Float
}

enum RenderError: Error { case arguments, unavailable, dispatch }

func render() throws {
  let args = CommandLine.arguments
  let cover = args.last == "cover"
  guard args.count == 6, let width = UInt32(args[2]), let height = UInt32(args[3]),
    let frames = Int(args[4]), let start = Float(cover ? "0" : args[5]),
    (1...8192).contains(width), (1...8192).contains(height), frames > 0
  else {
    throw RenderError.arguments
  }
  let bytes = Int(width * height * 4)
  guard let device = MTLCreateSystemDefaultDevice(),
    let queue = device.makeCommandQueue(),
    let buffer = device.makeBuffer(length: bytes, options: .storageModeShared)
  else {
    throw RenderError.unavailable
  }
  let shader = URL(fileURLWithPath: args[1])
  var source = try String(contentsOf: shader, encoding: .utf8)
  var files = ["Backdrop.metal"]
  if cover {
    source = "#define COVER 1\n" + source
    files.append("Cover.metal")
  }
  for file in files {
    let path = shader.deletingLastPathComponent().appendingPathComponent(file)
    let code = try String(contentsOf: path, encoding: .utf8)
    source = source.replacingOccurrences(of: "#include \"\(file)\"", with: code)
  }
  if width >= 7680 && !cover { source = "#define WIDE_TEN 1\n" + source }
  let library = try device.makeLibrary(source: source, options: nil)
  func pipeline(_ name: String) throws -> MTLComputePipelineState {
    guard let function = library.makeFunction(name: name) else { throw RenderError.unavailable }
    return try device.makeComputePipelineState(function: function)
  }
  let expose = try pipeline("expose")
  let develop = try pipeline("develop")
  let format = MTLTextureDescriptor.texture2DDescriptor(
    pixelFormat: .rgba16Float, width: Int(width), height: Int(height), mipmapped: true)
  format.usage = [.shaderRead, .shaderWrite]
  format.storageMode = .private
  guard let image = device.makeTexture(descriptor: format) else { throw RenderError.unavailable }
  let rgba = MTLTextureDescriptor.texture2DDescriptor(
    pixelFormat: .rgba8Unorm, width: Int(width), height: Int(height), mipmapped: true)
  rgba.usage = [.shaderRead]
  rgba.storageMode = .shared
  guard let foreground = device.makeTexture(descriptor: rgba) else { throw RenderError.unavailable }
  let grid = MTLSize(width: Int(width), height: Int(height), depth: 1)
  let group = MTLSize(width: 16, height: 8, depth: 1)

  for frame in 0..<frames {
    try autoreleasepool {
      guard let command = queue.makeCommandBuffer() else { throw RenderError.dispatch }
      // FFmpeg decodes Blender's straight-alpha PNG sequence into the foreground layer.
      let input = FileHandle.standardInput.readData(ofLength: bytes)
      guard input.count == bytes else { throw RenderError.arguments }
      input.withUnsafeBytes { src in
        foreground.replace(region: MTLRegionMake2D(0, 0, Int(width), Int(height)),
                           mipmapLevel: 0, withBytes: src.baseAddress!, bytesPerRow: Int(width) * 4)
      }
      var view = View(width: width, height: height, time: start + Float(frame) / 24)
      func dispatch(_ stage: MTLComputePipelineState, output: MTLBuffer? = nil) throws {
        guard let encoder = command.makeComputeCommandEncoder() else { throw RenderError.dispatch }
        encoder.setComputePipelineState(stage)
        encoder.setTexture(image, index: 0)
        if let output {
          encoder.setBuffer(output, offset: 0, index: 0)
          encoder.setTexture(foreground, index: 1)
        }
        encoder.setBytes(&view, length: MemoryLayout<View>.stride, index: 1)
        encoder.dispatchThreads(grid, threadsPerThreadgroup: group)
        encoder.endEncoding()
      }
      try dispatch(expose)
      guard let blit = command.makeBlitCommandEncoder() else { throw RenderError.dispatch }
      blit.generateMipmaps(for: image)
      blit.generateMipmaps(for: foreground)
      blit.endEncoding()
      try dispatch(develop, output: buffer)
      command.commit()
      command.waitUntilCompleted()
      if let error = command.error { throw error }
      let data = Data(bytesNoCopy: buffer.contents(), count: bytes, deallocator: .none)
      try FileHandle.standardOutput.write(contentsOf: data)
    }
  }
}

do { try render() } catch {
  FileHandle.standardError.write(Data("\(error)\n".utf8))
  exit(1)
}
