import Foundation

/// A child process whose stdout lines arrive as they are written. HelperProcess's `bytes.lines` reader held the
/// BizHawk client's few short log lines until the process exited, so the supervisor never saw "linked" in time.
public final class PlayProcess: HelperChannel, @unchecked Sendable {
  public let lines: AsyncStream<String>
  private let process = Process()
  private let stdin = Pipe()   // kept open: the BizHawk client reads console commands from it
  private let lock = NSLock()
  private var stopped = false

  private init(_ config: HelperConfig) throws {
    let stdout = Pipe()
    process.executableURL = config.executable
    process.arguments = config.arguments
    process.currentDirectoryURL = config.workingDirectory
    process.environment = config.environment
    process.standardInput = stdin
    process.standardOutput = stdout
    let (stream, continuation) = AsyncStream<String>.makeStream()
    lines = stream
    final class Buffer: @unchecked Sendable { var data = Data() }   // only touched by the handler, which runs serially
    let pending = Buffer()
    stdout.fileHandleForReading.readabilityHandler = { handle in
      let data = handle.availableData
      guard !data.isEmpty else {   // end of file: the process exited
        handle.readabilityHandler = nil
        if !pending.data.isEmpty { continuation.yield(String(decoding: pending.data, as: UTF8.self)) }
        continuation.finish()
        return
      }
      pending.data.append(data)
      while let newline = pending.data.firstIndex(of: 0x0A) {
        continuation.yield(String(decoding: pending.data[pending.data.startIndex..<newline], as: UTF8.self))
        pending.data.removeSubrange(pending.data.startIndex...newline)
      }
    }
    signal(SIGPIPE, SIG_IGN)
    try process.run()
  }

  public static func launch(_ config: HelperConfig) throws -> HelperChannel { try PlayProcess(config) }

  public func send(_ line: String) throws {
    if lock.withLock({ stopped }) { throw HelperClosed() }
    try stdin.fileHandleForWriting.write(contentsOf: Data((line + "\n").utf8))
  }

  /// Terminates the process (SIGTERM) by its own handle; safe to call more than once.
  public func stop() {
    guard lock.withLock({ defer { stopped = true }; return !stopped }) else { return }
    if process.isRunning { process.terminate() }
    try? stdin.fileHandleForWriting.close()
  }
}
