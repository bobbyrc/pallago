import Foundation

public enum LaunchStep: Int, CaseIterable, Sendable {
  case patch, retroArch, link, join

  public var title: String {
    switch self {
    case .patch: "Game patched"
    case .retroArch: "RetroArch opened"
    case .link: "Game linked"
    case .join: "Joining the room"
    }
  }
}

public enum StepState: Equatable, Sendable { case waiting, running, done, failed(String) }

/// Everything one Play press needs. `play` runs `helper/play.py`, `bridge` the RetroArch bridge.
public struct PlayPlan: Sendable {
  public var patch: URL, rom: URL, output: URL
  public var retroArch: URL, core: URL, networkConfig: URL
  public var address: String, playerName: String
  public var play: HelperConfig, bridge: HelperConfig

  public init(patch: URL, rom: URL, output: URL, retroArch: URL, core: URL, networkConfig: URL,
              address: String, playerName: String, play: HelperConfig, bridge: HelperConfig) {
    (self.patch, self.rom, self.output) = (patch, rom, output)
    (self.retroArch, self.core, self.networkConfig) = (retroArch, core, networkConfig)
    (self.address, self.playerName, self.play, self.bridge) = (address, playerName, play, bridge)
  }
}

/// The error in a `play.py` reply ({"error": ...} as the last line), or nil when it succeeded.
public func playScriptError(_ lines: [String]) -> String? {
  struct Reply: Decodable { let ok: Bool?; let error: String? }
  guard let last = lines.last, let reply = try? JSONDecoder().decode(Reply.self, from: Data(last.utf8)) else {
    return "Something went wrong inside Pallago."
  }
  return reply.ok == true ? nil : reply.error ?? "Something went wrong inside Pallago."
}

/// Starts and owns the game's processes (RetroArch, the bridge, the game client) and stops them by
/// their own handles: on quit, or when the player starts a new game. One game at a time.
@MainActor @Observable public final class PlaySupervisor {
  public static let shared = PlaySupervisor()

  /// RetroArch only listens for the bridge with network commands on; appended so the player's own config is untouched.
  public static let networkConfig = """
    network_cmd_enable = "true"
    network_cmd_port = "55355"
    config_save_on_exit = "false"

    """
  /// The BizHawk client logs this once it has reached the game through the bridge and recognised the ROM.
  static let linkedMarker = "Running handler for"

  public private(set) var steps: [StepState] = LaunchStep.allCases.map { _ in .waiting }
  public var isRunning: Bool { !running.isEmpty }

  private let launch: (HelperConfig) throws -> HelperChannel
  private let sleep: @Sendable (Duration) async throws -> Void
  private let linkTimeout: Duration
  private var running: [HelperChannel] = []
  private var generation = 0   // bumped by stop(); readers and waits from an older run are ignored
  private var patching: HelperChannel?
  private var linkWait: CheckedContinuation<String?, Never>?

  public init(launch: @escaping (HelperConfig) throws -> HelperChannel = PlayProcess.launch,
              linkTimeout: Duration = .seconds(90),
              sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }) {
    self.launch = launch
    self.linkTimeout = linkTimeout
    self.sleep = sleep
  }

  /// Runs a one-shot `play.py` command to the end and returns its output lines; a launch failure becomes an error reply.
  public func runScript(_ config: HelperConfig) async -> [String] {
    await runScript(config, tracked: false)
  }

  /// `tracked`: stop() also stops it, so a new game or quit doesn't wait for an old patch run.
  private func runScript(_ config: HelperConfig, tracked: Bool) async -> [String] {
    let channel: HelperChannel
    do { channel = try launch(config) } catch {
      return [#"{"error": "Pallago couldn't start its helper."}"#]
    }
    if tracked { patching = channel }
    var lines: [String] = []
    for await line in channel.lines { lines.append(line) }
    return lines
  }

  /// The launch steps in order; returns true once the tracker has joined. A failed step stops everything started.
  public func play(_ plan: PlayPlan, join: (_ address: String, _ playerName: String) async -> String?) async -> Bool {
    stop()
    let mine = generation
    steps = LaunchStep.allCases.map { _ in .waiting }

    steps[LaunchStep.patch.rawValue] = .running
    var patch = plan.play
    patch.arguments += ["patch", plan.patch.path, plan.rom.path, plan.output.path]
    if let error = playScriptError(await runScript(patch, tracked: true)) { return fail(.patch, error, mine) }
    guard mine == generation else { return false }
    steps[LaunchStep.patch.rawValue] = .done

    steps[LaunchStep.retroArch.rawValue] = .running
    do {
      try FileManager.default.createDirectory(at: plan.networkConfig.deletingLastPathComponent(), withIntermediateDirectories: true)
      try Self.networkConfig.write(to: plan.networkConfig, atomically: true, encoding: .utf8)
      let retroArch = HelperConfig(
        executable: RetroArchPaths.executable(of: plan.retroArch),
        arguments: ["-L", plan.core.path, "--appendconfig", plan.networkConfig.path, plan.output.path],
        workingDirectory: plan.output.deletingLastPathComponent(), environment: ProcessInfo.processInfo.environment)
      try start(retroArch, exit: "RetroArch closed before the game was linked.", mine)
    } catch {
      return fail(.retroArch, "Couldn't open RetroArch: \(error.localizedDescription)", mine)
    }
    steps[LaunchStep.retroArch.rawValue] = .done

    steps[LaunchStep.link.rawValue] = .running
    var client = plan.play
    client.arguments += ["client", plan.address]
    var bridge = plan.bridge
    bridge.environment["PYTHONUNBUFFERED"] = "1"   // log lines must arrive as they happen
    client.environment["PYTHONUNBUFFERED"] = "1"
    do {
      try start(bridge, exit: "The link to RetroArch stopped. Another emulator link may be running; quit it and try again.", mine)
      try start(client, exit: "The game client stopped unexpectedly.", mine, watchLink: true)
    } catch {
      return fail(.link, "Couldn't start the game link: \(error.localizedDescription)", mine)
    }
    let deadline = Task { [sleep, linkTimeout] in
      guard (try? await sleep(linkTimeout)) != nil else { return }
      self.resumeLink("RetroArch didn't answer. Check the game is running in RetroArch, then try again.", mine)
    }
    let linkError = await withCheckedContinuation { linkWait = $0 }
    deadline.cancel()
    if let linkError { return fail(.link, linkError, mine) }
    steps[LaunchStep.link.rawValue] = .done

    steps[LaunchStep.join.rawValue] = .running
    let joinError = await join(plan.address, plan.playerName)
    guard mine == generation else { return false }
    if let joinError {
      steps[LaunchStep.join.rawValue] = .failed(joinError)   // the game keeps running; only the tracker failed
      return false
    }
    steps[LaunchStep.join.rawValue] = .done
    return true
  }

  /// Stops every process this supervisor started. Safe to call more than once.
  public func stop() {
    generation += 1
    if let wait = linkWait {
      linkWait = nil
      wait.resume(returning: "Stopped.")
    }
    let old = running + [patching].compactMap { $0 }
    running = []
    patching = nil
    old.forEach { $0.stop() }
  }

  private func start(_ config: HelperConfig, exit message: String, _ mine: Int, watchLink: Bool = false) throws {
    let channel = try launch(config)
    running.append(channel)
    Task { @MainActor [weak self] in
      for await line in channel.lines where watchLink && line.contains(Self.linkedMarker) {
        self?.resumeLink(nil, mine)
      }
      self?.resumeLink(message, mine)   // the process ended: an error while linking, ignored afterwards
    }
  }

  private func resumeLink(_ error: String?, _ mine: Int) {
    guard mine == generation, let wait = linkWait else { return }
    linkWait = nil
    wait.resume(returning: error)
  }

  private func fail(_ step: LaunchStep, _ message: String, _ mine: Int) -> Bool {
    guard mine == generation else { return false }
    stop()
    steps[step.rawValue] = .failed(message)
    return false
  }
}
