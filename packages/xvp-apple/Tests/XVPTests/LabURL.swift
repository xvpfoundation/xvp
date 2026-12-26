import Foundation
import Testing

// A physical device has its own loopback interface, and another program can have the usual
// port. Keep every test request on the configured lab origin, including catalogue paths.
func labURL(_ path: String) throws -> URL {
  let origin = ProcessInfo.processInfo.environment["XVP_LAB"] ?? "http://127.0.0.1:5185"
  return try labResource(path, origin: origin)
}

private func labResource(_ path: String, origin: String) throws -> URL {
  guard let base = URL(string: origin), ["http", "https"].contains(base.scheme?.lowercased()),
    base.host?.isEmpty == false, base.user == nil, base.password == nil, base.query == nil,
    base.fragment == nil, base.path.isEmpty || base.path == "/",
    path.hasPrefix("/"), !path.hasPrefix("//"), !path.contains("\\"),
    let url = URL(string: path, relativeTo: base)?.absoluteURL, url.host == base.host,
    url.scheme == base.scheme, url.port == base.port
  else { throw URLError(.badURL) }
  return url
}

@Test func labOriginKeepsRelativeQueriesOnTheConfiguredHost() throws {
  let origin = "http://[::1]:5185/"
  let clip = try labResource("/event.m3u8?run=one", origin: origin)
  #expect(clip.absoluteString == origin + "event.m3u8?run=one")
  for path in ["//other.invalid/path", "/\\other.invalid/path", "http://outside.invalid"] {
    #expect(throws: URLError.self) { try labResource(path, origin: origin) }
  }
  for invalid in ["file:///tmp", "http://a:secret@host", "http://host/path", "http://host/?bad"] {
    #expect(throws: URLError.self) { try labResource("/", origin: invalid) }
  }
}
