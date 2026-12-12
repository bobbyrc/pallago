import Foundation
import Testing
@testable import PallagoCore

private let emeraldPatch = PatchInfo(game: "Pokemon Emerald", playerName: "Bridge", server: "",
                                baseChecksum: "605b89b67018abcea91e693a4dd25be3", resultFileEnding: ".gba")

@Suite struct PlayChecklistTests {
  @Test func decodesPlayInfo() throws {
    let line = #"{"game": "Pokemon Emerald", "player_name": "Bridge", "server": "", "base_checksum": "605b89b67018abcea91e693a4dd25be3", "result_file_ending": ".gba"}"#
    #expect(try JSONDecoder().decode(PatchInfo.self, from: Data(line.utf8)) == emeraldPatch)
  }

  @Test func missingRoomAddressAddsARow() {
    var setup = PlaySetup()
    #expect(playChecklist(patch: emeraldPatch, setup: setup).map(\.row) == [.roomAddress, .retroArch, .core, .rom])
    setup.roomAddress = "  127.0.0.1:38281 "
    #expect(playChecklist(patch: emeraldPatch, setup: setup)[0].done)
    #expect(playAddress(patch: emeraldPatch, setup: setup) == "127.0.0.1:38281")

    var hosted = emeraldPatch
    hosted.server = "archipelago.gg:38281"
    #expect(playChecklist(patch: hosted, setup: setup).map(\.row) == [.retroArch, .core, .rom])
    #expect(playAddress(patch: hosted, setup: setup) == "archipelago.gg:38281")
  }

  @Test func playEnablesOnlyWhenEveryRowIsDone() {
    var setup = PlaySetup()
    setup.roomAddress = "127.0.0.1:38281"
    setup.retroArch = URL(fileURLWithPath: "/Applications/RetroArch.app")
    setup.core = URL(fileURLWithPath: "/cores/mgba_libretro.dylib")
    setup.rom = .checking
    #expect(!canPlay(playChecklist(patch: emeraldPatch, setup: setup)))
    setup.rom = .wrong("That ROM isn't the version Pokemon Emerald needs.")
    let rows = playChecklist(patch: emeraldPatch, setup: setup)
    #expect(!canPlay(rows))
    #expect(rows.last?.detail == "That ROM isn't the version Pokemon Emerald needs.")
    setup.rom = .ok(URL(fileURLWithPath: "/roms/Emerald.zip"))
    #expect(canPlay(playChecklist(patch: emeraldPatch, setup: setup)))
    setup.core = nil
    #expect(!canPlay(playChecklist(patch: emeraldPatch, setup: setup)))
  }

  @Test func unsupportedGameCannotPlay() {
    let rows = playChecklist(patch: PatchInfo(game: "A Link to the Past", playerName: "Link"), setup: PlaySetup())
    #expect(rows.map(\.row) == [.unsupported])
    #expect(!canPlay(rows))
  }

  @Test func findsRetroArchAndTheCore() {
    let home = URL(fileURLWithPath: "/Users/p")
    let present: Set<String> = [
      "/Users/p/Applications/RetroArch.app/Contents/MacOS/RetroArch",
      "/Users/p/Library/Application Support/RetroArch/cores/mgba_libretro.dylib",
    ]
    let paths = RetroArchPaths(home: home, fileExists: { present.contains($0) })
    #expect(paths.retroArch(chosen: nil)?.path == "/Users/p/Applications/RetroArch.app")
    #expect(paths.retroArch(chosen: "/Volumes/X/RetroArch.app") == paths.retroArch(chosen: nil))   // a chosen app that's gone
    #expect(paths.core(PlayGame.supported["Pokemon Emerald"]!)?.lastPathComponent == "mgba_libretro.dylib")
    #expect(RetroArchPaths(home: home, fileExists: { _ in false }).retroArch(chosen: nil) == nil)
    #expect(RetroArchPaths.coreDownload(PlayGame.supported["Pokemon Emerald"]!).lastPathComponent == "mgba_libretro.dylib.zip")
  }

  @Test func scriptReplies() {
    #expect(playScriptError(["log line", #"{"ok": true}"#]) == nil)
    #expect(playScriptError([#"{"error": "That ROM isn't right."}"#]) == "That ROM isn't right.")
    #expect(playScriptError([]) == "Something went wrong inside Pallago.")
  }
}

/// Hands out fake processes in launch order and records each launch's config.
@MainActor private final class FakeLauncher {
  var configs: [HelperConfig] = []
  var channels: [FakeChannel] = []
  var failOn: Int?
  struct LaunchFailed: Error {}

  func launch(_ config: HelperConfig) throws -> HelperChannel {
    if failOn == configs.count { throw LaunchFailed() }
    configs.append(config)
    let channel = FakeChannel()
    channels.append(channel)
    if config.arguments.dropFirst().first == "patch" {   // the one-shot patch run answers and exits
      channel.push(#"{"ok": true}"#)
      channel.finish()
    }
    return channel
  }

  func waitForLaunches(_ n: Int) async {
    while configs.count < n { await Task.yield() }
  }
}

@MainActor @Suite(.timeLimit(.minutes(1))) struct PlaySupervisorTests {
  let plan = PlayPlan(
    patch: URL(fileURLWithPath: "/p/AP_1_P1_Bridge.apemerald"), rom: URL(fileURLWithPath: "/roms/Emerald.zip"),
    output: URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("pallago-test/AP_1_P1_Bridge.gba"),
    retroArch: URL(fileURLWithPath: "/Applications/RetroArch.app"), core: URL(fileURLWithPath: "/cores/mgba_libretro.dylib"),
    networkConfig: URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("pallago-test-\(UUID())/network.cfg"),
    address: "127.0.0.1:38281", playerName: "Bridge",
    play: HelperConfig(executable: URL(fileURLWithPath: "/py"), arguments: ["/h/play.py"], workingDirectory: URL(fileURLWithPath: "/"), environment: [:]),
    bridge: HelperConfig(executable: URL(fileURLWithPath: "/py"), arguments: ["/b/bridge.py"], workingDirectory: URL(fileURLWithPath: "/"), environment: [:]))

  private func make(_ launcher: FakeLauncher, _ sleeper: ManualSleeper = ManualSleeper()) -> PlaySupervisor {
    PlaySupervisor(launch: launcher.launch, sleep: sleeper.sleep)
  }

  @Test func happyPathRunsEveryStepThenJoins() async throws {
    let launcher = FakeLauncher()
    let supervisor = make(launcher)
    var joined: (String, String)?
    let run = Task { await supervisor.play(plan) { joined = ($0, $1); return nil } }
    await launcher.waitForLaunches(4)
    launcher.channels[3].push("Waiting to connect to BizHawk...")
    launcher.channels[3].push("Running handler for Pokemon Emerald")
    #expect(await run.value)
    #expect(supervisor.steps == [.done, .done, .done, .done])
    #expect(joined?.0 == "127.0.0.1:38281" && joined?.1 == "Bridge")

    let args = launcher.configs.map(\.arguments)
    #expect(args[0] == ["/h/play.py", "patch", plan.patch.path, plan.rom.path, plan.output.path])
    #expect(launcher.configs[1].executable.path == "/Applications/RetroArch.app/Contents/MacOS/RetroArch")
    #expect(args[1] == ["-L", "/cores/mgba_libretro.dylib", "--appendconfig", plan.networkConfig.path, plan.output.path])
    #expect(args[2] == ["/b/bridge.py"])
    #expect(args[3] == ["/h/play.py", "client", "127.0.0.1:38281"])
    #expect(try String(contentsOf: plan.networkConfig, encoding: .utf8).contains(#"network_cmd_enable = "true""#))
    #expect(supervisor.isRunning)
    #expect(!launcher.channels[1...].contains { $0.isStopped })

    supervisor.stop()   // quit, or a new game
    #expect(launcher.channels[1...].allSatisfy { $0.isStopped })
    #expect(!supervisor.isRunning)
  }

  @Test func patchFailureStopsThere() async {
    let launcher = FakeLauncher()
    let supervisor = PlaySupervisor(launch: { config in
      let channel = FakeChannel()
      channel.push(#"{"error": "That ROM isn't the version Pokemon Emerald needs."}"#)
      channel.finish()
      launcher.configs.append(config)
      return channel
    })
    #expect(await !supervisor.play(plan) { _, _ in nil })
    #expect(supervisor.steps == [.failed("That ROM isn't the version Pokemon Emerald needs."), .waiting, .waiting, .waiting])
    #expect(launcher.configs.count == 1)
  }

  @Test func retroArchThatWontOpen() async {
    let launcher = FakeLauncher()
    launcher.failOn = 1
    let supervisor = make(launcher)
    #expect(await !supervisor.play(plan) { _, _ in nil })
    guard case .failed(let message) = supervisor.steps[1] else { Issue.record("not failed"); return }
    #expect(message.hasPrefix("Couldn't open RetroArch"))
  }

  @Test func linkTimesOutAndStopsWhatItStarted() async {
    let launcher = FakeLauncher()
    let sleeper = ManualSleeper()
    let supervisor = make(launcher, sleeper)
    let run = Task { await supervisor.play(plan) { _, _ in nil } }
    await launcher.waitForLaunches(4)
    while sleeper.pending == 0 { await Task.yield() }
    sleeper.fire()
    #expect(await !run.value)
    #expect(supervisor.steps[2] == .failed("RetroArch didn't answer. Check the game is running in RetroArch, then try again."))
    #expect(launcher.channels[1...].allSatisfy { $0.isStopped })
  }

  @Test func retroArchClosingWhileLinkingFailsTheLink() async {
    let launcher = FakeLauncher()
    let supervisor = make(launcher)
    let run = Task { await supervisor.play(plan) { _, _ in nil } }
    await launcher.waitForLaunches(4)
    launcher.channels[1].finish()
    #expect(await !run.value)
    #expect(supervisor.steps[2] == .failed("RetroArch closed before the game was linked."))
  }

  @Test func refusedJoinLeavesTheGameRunning() async {
    let launcher = FakeLauncher()
    let supervisor = make(launcher)
    let run = Task { await supervisor.play(plan) { _, _ in "Couldn't reach that room." } }
    await launcher.waitForLaunches(4)
    launcher.channels[3].push("Running handler for Pokemon Emerald")
    #expect(await !run.value)
    #expect(supervisor.steps == [.done, .done, .done, .failed("Couldn't reach that room.")])
    #expect(supervisor.isRunning)
  }

  @Test func playingAgainStopsTheOldGame() async {
    let launcher = FakeLauncher()
    let supervisor = make(launcher)
    let first = Task { await supervisor.play(plan) { _, _ in nil } }
    await launcher.waitForLaunches(4)
    launcher.channels[3].push("Running handler for Pokemon Emerald")
    #expect(await first.value)
    let old = Array(launcher.channels[1...3])
    let second = Task { await supervisor.play(plan) { _, _ in nil } }
    await launcher.waitForLaunches(8)
    #expect(old.allSatisfy { $0.isStopped })
    launcher.channels[7].push("Running handler for Pokemon Emerald")
    #expect(await second.value)
    #expect(!launcher.channels[5...7].contains { $0.isStopped })
  }

  @Test func stopDuringPatchingEndsTheRun() async {
    let launcher = FakeLauncher()
    var patchRun: FakeChannel?
    let supervisor = PlaySupervisor(launch: { config in   // a patch run that never answers
      launcher.configs.append(config)
      let channel = FakeChannel()
      patchRun = channel
      return channel
    })
    let run = Task { await supervisor.play(plan) { _, _ in nil } }
    while patchRun == nil { await Task.yield() }
    supervisor.stop()
    #expect(patchRun?.isStopped == true)
    patchRun?.finish()   // what a real process does once stopped
    #expect(await !run.value)
  }
}

/// The real thing, by hand only: RetroArch, the bridge, the BizHawk client and the tracker against a local room.
/// PALLAGO_E2E_PATCH, PALLAGO_E2E_ROM, PALLAGO_E2E_ADDRESS (a room you host), PALLAGO_E2E_CONSOLE (a fifo feeding
/// that room's server console), PALLAGO_E2E_DIR (a temp dir for the patched game). Needs `mise run setup`.
@MainActor @Suite struct PlayEndToEnd {
  nonisolated static let env = ProcessInfo.processInfo.environment

  @Test(.enabled(if: env["PALLAGO_E2E_PATCH"] != nil)) func playsAndTracksACheck() async throws {
    let env = Self.env
    let base = try #require(HelperConfig.development())
    let paths = RetroArchPaths()
    let dir = URL(fileURLWithPath: env["PALLAGO_E2E_DIR"]!)
    let plan = PlayPlan(
      patch: URL(fileURLWithPath: env["PALLAGO_E2E_PATCH"]!), rom: URL(fileURLWithPath: env["PALLAGO_E2E_ROM"]!),
      output: dir.appendingPathComponent("game.gba"),
      retroArch: try #require(paths.retroArch(chosen: nil)),
      core: try #require(paths.core(PlayGame.supported["Pokemon Emerald"]!)),
      networkConfig: dir.appendingPathComponent("network.cfg"),
      address: env["PALLAGO_E2E_ADDRESS"]!, playerName: "Bridge",
      play: base.running("play.py"), bridge: base.running("../bridge/ra_bizhawk_bridge.py"))
    let store = SessionStore()
    let client = APClient(store: store)
    let supervisor = PlaySupervisor()
    defer { supervisor.stop(); client.disconnect() }

    let joined = await supervisor.play(plan) { address, player in
      Task { await client.connect(address: address, slotName: player, password: nil) }
      for _ in 0..<300 {
        try? await Task.sleep(for: .milliseconds(100))
        if client.status == .connected { return nil }
        if case .refused(let message) = client.status { return message }
      }
      return "timed out"
    }
    #expect(joined, "steps: \(supervisor.steps)")
    #expect(store.state.game == "Pokemon Emerald")
    let before = store.state.doneCount

    // A check arrives: the server marks a location found, and the tracker sees it.
    let names = try #require(store.state.data["Pokemon Emerald"]).location_name_to_id
    let unchecked = try #require(names.filter { store.state.allLocations.subtracting(store.state.checked).contains($0.value) }.keys.sorted().first)
    let console = try FileHandle(forWritingTo: URL(fileURLWithPath: env["PALLAGO_E2E_CONSOLE"]!))
    console.write(Data("/send_location Bridge \(unchecked)\n".utf8))
    for _ in 0..<100 where store.state.doneCount == before { try await Task.sleep(for: .milliseconds(100)) }
    #expect(store.state.doneCount == before + 1)
    print("e2e: checked \(unchecked); \(store.state.slotName) \(store.state.doneCount) of \(store.state.totalCount) checks")
  }
}
