#if DEBUG && ((os(iOS) && targetEnvironment(simulator)) || os(macOS))
  import AVFoundation
  #if os(macOS)
    import AppKit
  #else
    import UIKit
  #endif
  import Testing
  import os

  @testable import XVP

  private let keyPort = ProcessInfo.processInfo.environment["XVP_KEY_PORT"].flatMap(UInt16.init)

  private final class WithholdingKeys: NSObject, AVAssetResourceLoaderDelegate {
    // Both resource loader callbacks execute on the serial main queue.
    private var waiting: [AVAssetResourceLoadingRequest] = []
    private(set) var closed = 0
    @MainActor func finish() {
      closed += 1
      let requests = waiting
      waiting.removeAll()
      for request in requests {
        request.finishLoading(with: URLError(.cancelled))
        cancelled.withLock { $0 += 1 }
      }
    }
    let started = OSAllocatedUnfairLock(initialState: 0)
    let cancelled = OSAllocatedUnfairLock(initialState: 0)
    func resourceLoader(
      _ loader: AVAssetResourceLoader,
      shouldWaitForLoadingOfRequestedResource request: AVAssetResourceLoadingRequest
    ) -> Bool {
      guard request.request.url?.scheme == "xvpfixture" else { return false }
      waiting.append(request)
      started.withLock { $0 += 1 }
      if closed > 0 {
        waiting.removeLast()
        request.finishLoading(with: URLError(.cancelled))
        cancelled.withLock { $0 += 1 }
      }
      return true
    }

    func resourceLoader(
      _ loader: AVAssetResourceLoader, didCancel request: AVAssetResourceLoadingRequest
    ) {
      guard let index = waiting.firstIndex(where: { $0 === request }) else { return }
      waiting.remove(at: index)
      cancelled.withLock { $0 += 1 }
    }
  }

  private final class RotatingKeys: NSObject, AVContentKeySessionDelegate,
    AVAssetResourceLoaderDelegate
  {
    let useSession: Bool
    func resourceLoader(
      _ resourceLoader: AVAssetResourceLoader,
      shouldWaitForLoadingOfRequestedResource request: AVAssetResourceLoadingRequest
    ) -> Bool {
      guard let url = request.request.url, let data = material[url] else { return false }
      if useSession {
        request.contentInformationRequest?.contentType = AVStreamingKeyDeliveryContentKeyType
      } else {
        supplied.withLock { _ = $0.insert(url) }
        request.dataRequest?.respond(with: data)
      }
      request.finishLoading()
      return true
    }
    let material: [URL: Data]
    let supplied = OSAllocatedUnfairLock(initialState: Set<URL>())
    let accepted = OSAllocatedUnfairLock(initialState: Set<URL>())

    private func fixture(_ request: AVContentKeyRequest) -> URL? {
      // Only accept exact identifiers from this run's generated playlist.
      let id = request.identifier
      let raw = (id as? URL)?.absoluteString ?? (id as? String)
      return material.keys.first { $0.absoluteString == raw }
    }

    func contentKeySession(
      _ session: AVContentKeySession, contentKeyRequestDidSucceed request: AVContentKeyRequest
    ) {
      if let url = fixture(request) { accepted.withLock { _ = $0.insert(url) } }
    }

    func contentKeySession(
      _ session: AVContentKeySession, contentKeyRequest request: AVContentKeyRequest,
      didFailWithError error: any Error
    ) {
      Issue.record("Lab key failed with code \((error as NSError).code)")
    }

    init(port: UInt16, useSession: Bool) async throws {
      self.useSession = useSession
      let loader = URLSession(configuration: .ephemeral)
      defer { loader.invalidateAndCancel() }
      var parts = [URL: Data]()
      for i in 0..<3 {
        let local = try #require(URL(string: "http://127.0.0.1:\(port)/material/\(i)"))
        let id = try #require(URL(string: "xvpfixture://key/\(i)"))
        let (key, response) = try await loader.data(from: local)
        guard (response as? HTTPURLResponse)?.statusCode == 200, key.count == 16 else {
          throw XVPError.invalidSource
        }
        parts[id] = key
      }
      material = parts
    }

    func contentKeySession(_ session: AVContentKeySession, didProvide request: AVContentKeyRequest)
    {
      guard let url = fixture(request), let data = material[url] else {
        Issue.record("Unexpected key request")
        request.processContentKeyResponseError(XVPError.invalidSource)
        return
      }
      supplied.withLock { _ = $0.insert(url) }
      request.processContentKeyResponse(
        AVContentKeyResponse(clearKeyData: data, initializationVector: nil))
    }
  }

  extension CodecTests {
    @Test(.enabled(if: keyPort != nil), arguments: [false, true])
    func cancelKeyRequest(replace: Bool) async throws {
      let port = try #require(keyPort)
      let stream = try #require(URL(string: "http://127.0.0.1:\(port)/rotate.m3u8"))
      let provider = WithholdingKeys()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let loading = Task {
        let asset = AVURLAsset(url: stream)
        asset.resourceLoader.setDelegate(provider, queue: .main)
        try await player.openManagedAsset(asset, autoplay: true, onClose: { provider.finish() })
      }
      defer { loading.cancel() }
      defer {
        print(
          "XVP KEYS replace=\(replace) started=\(provider.started.withLock { $0 }) cancelled=\(provider.cancelled.withLock { $0 })"
        )
      }
      try await wait(player, timeout: .seconds(3)) { provider.started.withLock { $0 > 0 } }
      #expect(player.software == nil && player.currentTime == 0)
      if replace {
        let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
        try await player.open(clip, autoplay: true, decoding: .software)
      } else {
        loading.cancel()
      }
      await #expect(throws: CancellationError.self) { try await loading.value }
      try await wait(player, timeout: .seconds(2)) {
        provider.cancelled.withLock { $0 } == provider.started.withLock { $0 }
      }
      #expect(player.managedAsset == nil)
      #expect(provider.closed == 1)
      if replace {
        try await wait(player) { player.currentTime > 0.3 }
        #expect(player.software != nil && player.reconnectAttempts == 0)
      } else {
        #expect(player.state == .idle && player.output.currentItem == nil)
      }
    }
    @Test(.enabled(if: keyPort != nil))
    func rotateHLSKeys() async throws {
      try await rotate(session: false)
    }

    @Test(.enabled(if: keyPort != nil))
    func rotateSessionKeys() async throws {
      try await rotate(session: true)
    }

    private func rotate(session: Bool) async throws {
      let port = try #require(keyPort)
      let stream = try #require(URL(string: "http://127.0.0.1:\(port)/rotate.m3u8"))
      let keys = session ? AVContentKeySession(keySystem: .clearKey) : nil
      let provider = try await RotatingKeys(port: port, useSession: session)
      let asset = AVURLAsset(url: stream)
      keys?.setDelegate(provider, queue: .main)
      keys?.addContentKeyRecipient(asset)
      asset.resourceLoader.setDelegate(provider, queue: .main)
      let player = XVPPlayer()
      player.isMuted = true
      let layer = AVPlayerLayer(player: player.output)
      layer.frame = CGRect(x: 0, y: 0, width: 480, height: 270)
      #if os(macOS)
        _ = NSApplication.shared
        let window = NSPanel(
          contentRect: layer.frame, styleMask: [.borderless, .nonactivatingPanel],
          backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let view = try #require(window.contentView)
        view.wantsLayer = true
        let host = try #require(view.layer)
      #else
        let scene = try #require(
          UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let host = try #require(scene.windows.first(where: { $0.isKeyWindow })?.layer)
      #endif
      layer.frame = host.bounds
      host.addSublayer(layer)
      CATransaction.flush()
      defer {
        layer.removeFromSuperlayer()
        withExtendedLifetime(host) {}
        layer.player = nil
        player.close()
        keys?.removeContentKeyRecipient(asset)
        keys?.expire()
        print("XVP KEYS supplied=\(provider.supplied.withLock { $0.count })")
      }
      if let keys, ProcessInfo.processInfo.environment["XVP_KEY_PRELOAD"] == "1" {
        for id in provider.material.keys {
          keys.processContentKeyRequest(withIdentifier: id, initializationData: nil)
        }
        try await wait(player, timeout: .seconds(3)) {
          provider.accepted.withLock { $0.count } == 3
        }
        print("XVP KEYS accepted=3")
      }
      try await player.openManagedAsset(asset, using: keys, autoplay: true)
      CATransaction.flush()
      try await wait(player, timeout: .seconds(3)) { layer.isReadyForDisplay }
      print(
        "XVP KEYS ready=\(layer.isReadyForDisplay) size=\(String(describing: player.output.currentItem?.presentationSize)) time=\(player.currentTime)"
      )
      #expect(player.output.currentItem?.presentationSize == CGSize(width: 480, height: 270))
      try await wait(player, timeout: .seconds(10)) { player.state == .ended }
      let stats = try #require(await player.statistics())
      print(
        "XVP KEYS ended=\(player.currentTime) drops=\(stats.droppedFrames ?? -1) stalls=\(stats.stalls ?? -1)"
      )
      #expect(player.currentTime > 5.9 && player.software == nil && player.reconnectAttempts == 0)
      #expect(provider.supplied.withLock { $0.count } == 3)
      if session {
        try await wait(player, timeout: .seconds(2)) {
          provider.accepted.withLock { $0.count } == 3
        }
        print("XVP KEYS accepted=3")
      }
      #expect(stats.droppedFrames == 0 && stats.stalls == 0)
      try await player.seek(to: 2.25)
      #expect(player.state == .paused && abs(player.currentTime - 2.25) < 0.05)
      #expect(!player.canStepForward && !player.canStepBackward)
      #expect(await player.snapshot() == nil)
      #expect(try await player.scrubPreview(at: 2.25) == nil)
      #expect(player.previewWorker == 0 && player.snapshotFile == nil)
      try await player.shutdown(timeout: .seconds(2))
    }
  }
#endif
