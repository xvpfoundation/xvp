import Testing
import WebKit

@testable import XVP

@Suite(.serialized) @MainActor
struct PeerTests {
  @Test func boundsAndCancellation() async throws {
    for url in ["https://example.invalid", "turn:", "stun:bad address", "turn:user@host"] {
      #expect(throws: XVPError.invalidSource) { try XVPWebRTCReceiver.Server(url: url) }
    }
    let server = try XVPWebRTCReceiver.Server(
      url: "turns:example.invalid", username: "test", credential: "sample")
    #expect(!String(reflecting: server).contains("sample"))
    let peer = XVPWebRTCReceiver()
    defer { peer.close() }
    await #expect(throws: XVPError.invalidSource) {
      try await peer.answer(offer: String(repeating: "x", count: 131073))
    }
    await #expect(throws: XVPError.invalidSource) {
      try await peer.answer(offer: "test", servers: Array(repeating: server, count: 9))
    }
    let cancelled = Task { try await peer.answer(offer: "cancelled") }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    await #expect(throws: XVPError.invalidSource) {
      try await peer.answer(offer: "m=application 9 UDP/DTLS/SCTP webrtc-datachannel")
    }
    #expect(peer.view.subviews.isEmpty)
    try await peer.shutdown()
  }

  @Test(arguments: [false, true])
  func localReceiver(cancel: Bool) async throws {
    let c = WKWebViewConfiguration()
    c.websiteDataStore = .nonPersistent()
    #if os(iOS)
      c.allowsInlineMediaPlayback = true
    #endif
    c.mediaTypesRequiringUserActionForPlayback = []
    let web = WKWebView(frame: .init(x: 0, y: 0, width: 5, height: 5), configuration: c)
    #if os(macOS)
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 320, height: 180),
        styleMask: .borderless, backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.isRestorable = false
      window.hidesOnDeactivate = false
      let screen = try #require(NSScreen.screens.first).visibleFrame
      window.setFrameTopLeftPoint(NSPoint(x: screen.maxX - 338, y: screen.minY + 198))
      window.orderFrontRegardless()
      defer { window.close() }
      let host = try #require(window.contentView)
    #else
      let scene = try #require(
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
      let host = try #require(scene.windows.first(where: { $0.isKeyWindow }))
    #endif
    host.addSubview(web)
    defer {
      web.stopLoading()
      web.removeFromSuperview()
      web.loadHTMLString("", baseURL: nil)
    }
    web.loadHTMLString(
      "<html><body><video playsinline muted></video></body></html>",
      baseURL: URL(string: "https://xvp.invalid/"))
    let start = ContinuousClock.now
    while web.isLoading {
      try #require(ContinuousClock.now < start + .seconds(5))
      try await Task.sleep(for: .milliseconds(20))
    }
    let receiver = XVPWebRTCReceiver()
    receiver.view.frame = host.bounds
    #if os(macOS)
      host.addSubview(receiver.view, positioned: .below, relativeTo: web)
      host.layoutSubtreeIfNeeded()
      #expect(receiver.web.frame.size == host.bounds.size)
    #else
      host.addSubview(receiver.view)
      host.bringSubviewToFront(web)
    #endif
    defer {
      receiver.close()
      receiver.view.removeFromSuperview()
    }
    func js(_ web: WKWebView, _ body: String, _ args: [String: Any] = [:]) async throws -> String {
      let value = try await web.callAsyncJavaScript(
        "return Promise.race([(async()=>{\n" + body
          + "\n})(),new Promise((_,reject)=>setTimeout(()=>reject(Error(window.phase||'signaling')),5000))])",
        arguments: args, in: nil, contentWorld: .page)
      guard let string = value as? String else { throw XVPError.invalidSource }
      return string
    }
    var urls: [String] = []
    #if os(macOS)
      if let value = ProcessInfo.processInfo.environment["XVP_MAC_RTC_STUN_PORT"] {
        let port = try #require(UInt16(value))
        try #require(port > 0)
        urls = ["stun:127.0.0.1:\(port)"]
      }
    #endif
    let offer = try await js(
      web,
      """
      const a = new RTCPeerConnection({iceServers:urls.map(urls=>({urls}))})
      const context = new AudioContext()
      const canvas = document.createElement('canvas')
      canvas.width = 160
      canvas.height = 90
      const paint = canvas.getContext('2d')
      const source = canvas.captureStream(20)
      const destination = context.createMediaStreamDestination()
      const tone = context.createOscillator()
      tone.connect(destination)
      tone.start()
      source.addTrack(destination.stream.getAudioTracks()[0])
      let step=0
      const tick=setInterval(()=>{paint.fillStyle = step++ % 10 < 5 ? '#20ed20' : '#ee2020'
        paint.fillRect(0,0,160,90)},50)
      const pending = []
      a.onicecandidate = ({candidate})=>{ if (candidate) pending.push(JSON.stringify(candidate.toJSON())) }
      for (const t of source.getTracks()) a.addTrack(t, source)
      window.sender={a,context,source,tick,pending}
      window.phase='resume'
      await context.resume()
      window.phase='offer'
      const offer=await a.createOffer()
      window.phase='local'
      await a.setLocalDescription(offer)
      window.phase='remote'
      return offer.sdp
      """, ["urls": urls])
    print("XVP PEER offer after \(start.duration(to: .now))")
    let servers = try urls.map { try XVPWebRTCReceiver.Server(url: $0) }
    let answer = try await receiver.answer(offer: offer, servers: servers)
    print("XVP PEER answer after \(start.duration(to: .now))")
    try #require(answer.contains("a=recvonly"))
    _ = try await js(
      web, "await sender.a.setRemoteDescription({type:'answer',sdp:answer}); return 'ok'",
      ["answer": answer])
    let deadline = ContinuousClock.now + .seconds(7)
    var local = 0
    var remote = 0
    while ContinuousClock.now < deadline {
      let candidates = try await js(web, "return JSON.stringify(sender.pending.splice(0))")
      for candidate in try JSONDecoder().decode([String].self, from: Data(candidates.utf8)) {
        try await receiver.addCandidate(candidate)
        remote += 1
      }
      for candidate in try await receiver.takeCandidates() {
        _ = try await js(
          web, "await sender.a.addIceCandidate(JSON.parse(message)); return 'ok'",
          ["message": candidate])
        local += 1
      }
      let info = try await receiver.status()
      if info.connection == "connected" && info.video && info.audio { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    let before = try await receiver.status()
    print("XVP PEER candidates=\(local)/\(remote) before=\(before)")
    try #require(before.paused && before.connection == "connected" && before.audio && before.video)
    try await receiver.play()
    let signals = try await js(
      receiver.web,
      """
      const {stream, video}=window.peer
      const context=new AudioContext()
      await context.resume()
      const analyser=context.createAnalyser()
      context.createMediaStreamSource(stream).connect(analyser)
      const pcm=new Float32Array(analyser.fftSize)
      const canvas=document.createElement('canvas').getContext('2d',{willReadFrequently:true})
      let peak=0,red=false,green=false
      const end=performance.now()+3500
      while(performance.now()<end) {
        canvas.drawImage(video,0,0,1,1)
        const [r,g]=canvas.getImageData(0,0,1,1).data
        if(r>150&&g<100)red=true
        if(g>150&&r<100)green=true
        analyser.getFloatTimeDomainData(pcm)
        peak=Math.max(peak,...pcm)
        if(peak>0.01 && red && green && video.currentTime>0.6)break
        await new Promise(resolve=>setTimeout(resolve,30))
      }
      await context.close()
      return [red,green,peak>0.01].join('/')
      """)
    let playing = try await receiver.status()
    print("XVP PEER picture/audio=\(signals) playing=\(playing)")
    #expect(signals == "true/true/true")
    #expect(
      playing.muted && !playing.paused && playing.width == 160 && playing.height == 90
        && playing.seconds > 0.5)
    try await receiver.pause()
    let paused = try await receiver.status()
    #expect(paused.paused)
    await #expect(throws: XVPError.invalidSource) { try await receiver.answer(offer: "replace") }
    await #expect(throws: XVPError.invalidSource) { try await receiver.addCandidate("{}") }
    await #expect(throws: XVPError.invalidSource) {
      try await receiver.addCandidate(String(repeating: "x", count: 4097))
    }
    try await receiver.play()
    try await Task.sleep(for: .milliseconds(300))
    let resumed = try await receiver.status()
    #expect(resumed.seconds > paused.seconds && !resumed.paused)
    if cancel {
      // Simulate an unresolved play promise. Closing must resume the Swift
      // caller even if the script never returns to the completion handler.
      _ = try await js(
        receiver.web,
        """
        peer.video.play = () => new Promise(resolve=>{window.pendingPlay=resolve})
        return 'ok'
        """)
      let blocked = Task { try await receiver.play() }
      let end = ContinuousClock.now + .seconds(2)
      while try await js(receiver.web, "return typeof window.pendingPlay") != "function" {
        try #require(ContinuousClock.now < end)
        try await Task.sleep(for: .milliseconds(20))
      }
      let at = ContinuousClock.now
      blocked.cancel()
      await #expect(throws: CancellationError.self) { try await blocked.value }
      let elapsed = at.duration(to: .now)
      print("XVP PEER cancelled=\(elapsed)")
      #expect(elapsed < .seconds(1))
    }
    try await receiver.shutdown()
    #expect(receiver.view.subviews.isEmpty)
    await #expect(throws: XVPError.invalidSource) { try await receiver.play() }
    _ = try await js(
      web,
      "sender.a.close();clearInterval(sender.tick);sender.source.getTracks().forEach(t=>t.stop());await sender.context.close();return 'ok'"
    )
  }
}
