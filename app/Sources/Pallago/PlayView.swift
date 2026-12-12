import AppKit
import PallagoCore
import SwiftUI
import UniformTypeIdentifiers

/// From a patch file to playing: a checklist of only what this game needs, then the launch steps.
struct PlayView: View {
  let patch: URL
  let client: APClient
  let onDone: () -> Void
  @State private var supervisor = PlaySupervisor.shared
  @State private var info: PatchInfo?
  @State private var loadError = ""
  @State private var setup = PlaySetup()
  @State private var launching = false
  @State private var installing = false
  @State private var coreError = ""
  @State private var choosingRom = false
  @State private var choosingRetroArch = false
  @AppStorage("retroArchPath") private var retroArchPath = ""
  @Environment(\.colorScheme) private var scheme

  init(patch: URL, client: APClient, onDone: @escaping () -> Void) {
    self.patch = patch
    self.client = client
    self.onDone = onDone
  }

  private func c(_ t: Token) -> Color { Theme.color(t, scheme) }
  private let paths = RetroArchPaths()

  var body: some View {
    ScrollView { card.padding(.vertical, 24).frame(maxWidth: .infinity) }
      .task { await load() }
      .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
        refresh()   // the player may have just installed RetroArch or a core
      }
      .fileImporter(isPresented: $choosingRom, allowedContentTypes: [.data]) { result in
        if case .success(let url) = result { Task { await checkRom(url) } }
      }
      .fileImporter(isPresented: $choosingRetroArch, allowedContentTypes: [.application]) { result in
        if case .success(let url) = result { retroArchPath = url.path; refresh() }
      }
  }

  private var card: some View {
    VStack(alignment: .leading, spacing: 16) {
      Button(action: onDone) {
        Label("Home", systemImage: "chevron.left").font(.system(size: 12)).foregroundStyle(c(.muted))
      }
      .buttonStyle(.plain)
      .disabled(launching && supervisor.steps.contains(.running))
      if let info {
        if launching { launchSteps(info) } else { checklist(info) }
      } else if loadError.isEmpty {
        ProgressView().controlSize(.small).frame(maxWidth: .infinity)
      } else {
        header("Can't open this file", loadError)
      }
    }
    .padding(24)
    .frame(width: 480)
    .background(c(.panel), in: RoundedRectangle(cornerRadius: 12))
    .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(c(.separator)))
  }

  // MARK: checklist

  private func checklist(_ info: PatchInfo) -> some View {
    let rows = playChecklist(patch: info, setup: setup)
    let room = info.server.isEmpty ? "" : " · room \(info.server)"
    return VStack(alignment: .leading, spacing: 14) {
      header(info.game, "Playing as \(info.playerName)\(room)")
      Text("Read from your patch file. Check these, then you're in:").font(.system(size: 12)).foregroundStyle(c(.muted))
      rowList(rows.enumerated().map { index, item in AnyView(checklistRow(item, number: index + 1)) })
      Button { Task { await play(info) } } label: { Text("Play").frame(maxWidth: .infinity) }
        .buttonStyle(AccentButtonStyle(enabled: canPlay(rows)))
        .disabled(!canPlay(rows))
        .keyboardShortcut(.defaultAction)
    }
  }

  private func checklistRow(_ item: ChecklistItem, number: Int) -> some View {
    HStack(alignment: .center, spacing: 12) {
      mark(item.done ? .done : .waiting, number: number)
      VStack(alignment: .leading, spacing: 2) {
        Text(item.title).font(.system(size: 13, weight: .semibold)).foregroundStyle(c(.text))
        if item.row == .roomAddress {
          TextField("archipelago.gg:38281", text: $setup.roomAddress)
            .textFieldStyle(.roundedBorder).font(.system(size: 12))
            .accessibilityLabel("Room address")
        }
        Text(rowDetail(item)).font(.system(size: 12))
          .foregroundStyle(c(isProblem(item) ? .hint : .muted))
          .fixedSize(horizontal: false, vertical: true)
      }
      Spacer(minLength: 8)
      if !item.done { fix(item) }
    }
    .accessibilityElement(children: .contain)
  }

  private func rowDetail(_ item: ChecklistItem) -> String {
    item.row == .core && !coreError.isEmpty ? coreError : item.detail
  }

  private func isProblem(_ item: ChecklistItem) -> Bool {
    if item.row == .core { return !coreError.isEmpty }
    if item.row == .rom, case .wrong = setup.rom { return true }
    return false
  }

  @ViewBuilder private func fix(_ item: ChecklistItem) -> some View {
    switch item.row {
    case .retroArch:
      VStack(alignment: .trailing, spacing: 4) {
        Button("Get RetroArch") { NSWorkspace.shared.open(URL(string: "https://www.retroarch.com/?page=platforms")!) }
          .buttonStyle(AccentButtonStyle())
        Button("I have it elsewhere…") { choosingRetroArch = true }
          .buttonStyle(.plain).font(.system(size: 11)).foregroundStyle(c(.muted))
      }
    case .core:
      if installing {
        ProgressView().controlSize(.small)
      } else if coreError.isEmpty {
        Button("Install") { Task { await installCore() } }.buttonStyle(AccentButtonStyle())
      } else {
        Button("Open RetroArch") { openRetroArch() }.buttonStyle(AccentButtonStyle())
      }
    case .rom:
      if setup.rom == .checking {
        ProgressView().controlSize(.small)
      } else {
        Button("Choose file…") { choosingRom = true }.buttonStyle(AccentButtonStyle())
      }
    case .roomAddress, .unsupported:
      EmptyView()
    }
  }

  // MARK: launch steps

  private func launchSteps(_ info: PatchInfo) -> some View {
    let steps = supervisor.steps
    let failed = steps.contains { if case .failed = $0 { true } else { false } }
    return VStack(alignment: .leading, spacing: 14) {
      header("Starting your game", failed ? "Something needs your attention." : "This takes a few seconds.")
      rowList(LaunchStep.allCases.map { step in
        AnyView(HStack(spacing: 12) {
          mark(steps[step.rawValue], number: step.rawValue + 1)
          VStack(alignment: .leading, spacing: 2) {
            Text(step.title).font(.system(size: 13, weight: .semibold)).foregroundStyle(c(.text))
            Text(stepDetail(step, steps[step.rawValue], info)).font(.system(size: 12))
              .foregroundStyle(c(steps[step.rawValue].isFailed ? .hint : .muted))
              .fixedSize(horizontal: false, vertical: true)
          }
          Spacer(minLength: 0)
        }.accessibilityElement(children: .combine))
      })
      if failed {
        HStack(spacing: 10) {
          Button("Try again") { Task { await play(info) } }.buttonStyle(AccentButtonStyle())
          Button("Back to the checklist") { launching = false; refresh() }
            .buttonStyle(.plain).font(.system(size: 12)).foregroundStyle(c(.muted))
        }
      } else {
        Text("Then the tracker opens by itself.").font(.system(size: 12)).foregroundStyle(c(.muted))
          .frame(maxWidth: .infinity)
      }
    }
  }

  private func stepDetail(_ step: LaunchStep, _ state: StepState, _ info: PatchInfo) -> String {
    if case .failed(let message) = state { return message }
    switch step {
    case .patch: return state == .done ? "Saved in Pallago's own folder; your ROM is untouched" : "Applying your patch to a copy of your ROM"
    case .retroArch: return state == .done ? "\(info.game) is running" : "Opening the game in RetroArch"
    case .link: return state == .done ? "Pallago can see your game" : "Waiting for the game to start in RetroArch"
    case .join: return "Connecting to \(playAddress(patch: info, setup: setup))"
    }
  }

  // MARK: shared pieces

  private func header(_ title: String, _ subtitle: String) -> some View {
    HStack(spacing: 12) {
      RoundedRectangle(cornerRadius: 10)
        .fill(LinearGradient(colors: [c(.tileTop), c(.tileBottom)], startPoint: .topLeading, endPoint: .bottomTrailing))
        .frame(width: 44, height: 44)
        .accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 2) {
        Text(title).font(.rounded(19)).foregroundStyle(c(.text)).accessibilityAddTraits(.isHeader)
        Text(subtitle).font(.system(size: 12)).foregroundStyle(c(.muted))
      }
    }
  }

  private func rowList(_ rows: [AnyView]) -> some View {
    VStack(spacing: 0) {
      ForEach(rows.indices, id: \.self) { i in
        if i > 0 { c(.separator).frame(height: 1) }
        rows[i].padding(.horizontal, 14).padding(.vertical, 11)
      }
    }
    .background(c(.window), in: RoundedRectangle(cornerRadius: 12))
    .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(c(.separator)))
  }

  /// A filled check when done, a spinner while running, "!" when failed, else the step's number.
  private func mark(_ state: StepState, number: Int) -> some View {
    ZStack {
      switch state {
      case .done:
        Circle().fill(c(.accent))
        Image(systemName: "checkmark").font(.system(size: 11, weight: .bold)).foregroundStyle(c(.onAccent))
      case .running:
        Circle().fill(c(.track))
        ProgressView().controlSize(.mini)
      case .failed:
        Circle().fill(c(.hint))
        Image(systemName: "exclamationmark").font(.system(size: 11, weight: .bold)).foregroundStyle(c(.onAccent))
      case .waiting:
        Circle().strokeBorder(c(.muted), lineWidth: 1.5)
        Text("\(number)").font(.system(size: 11, weight: .bold)).foregroundStyle(c(.muted))
      }
    }
    .frame(width: 22, height: 22)
    .accessibilityLabel(state.label)
  }

  // MARK: actions

  private func load() async {
    PlayView.stopOnQuit()
    guard let base = Self.scriptBase() else { loadError = "Pallago's helper isn't installed, so it can't read patch files."; return }
    var config = base.running("play.py")
    config.arguments += ["info", patch.path]
    let lines = await supervisor.runScript(config)
    guard let decoded = lines.last.flatMap({ try? JSONDecoder().decode(PatchInfo.self, from: Data($0.utf8)) }) else {
      loadError = playScriptError(lines) ?? "Something went wrong inside Pallago."
      return
    }
    info = decoded
    refresh()
    if let remembered = UserDefaults.standard.string(forKey: romKey(decoded)), FileManager.default.fileExists(atPath: remembered) {
      await checkRom(URL(fileURLWithPath: remembered))
    }
  }

  private func refresh() {
    setup.retroArch = paths.retroArch(chosen: retroArchPath.isEmpty ? nil : retroArchPath)
    if let info, let game = PlayGame.supported[info.game] {
      setup.core = paths.core(game)
      if setup.core != nil { coreError = "" }
    }
  }

  private func romKey(_ info: PatchInfo) -> String { "rom.\(info.baseChecksum.isEmpty ? info.game : info.baseChecksum)" }

  private func checkRom(_ url: URL) async {
    guard let info, let base = Self.scriptBase() else { return }
    setup.rom = .checking
    var config = base.running("play.py")
    config.arguments += ["rom", patch.path, url.path]
    if let error = playScriptError(await supervisor.runScript(config)) {
      setup.rom = .wrong(error)
    } else {
      setup.rom = .ok(url)
      UserDefaults.standard.set(url.path, forKey: romKey(info))
    }
  }

  private func installCore() async {
    guard let info, let game = PlayGame.supported[info.game] else { return }
    installing = true
    defer { installing = false }
    do {
      try await paths.installCore(game)
    } catch {
      coreError = "Couldn't install it automatically. Open RetroArch, choose Load Core, then Download a Core, and pick “Nintendo - Game Boy Advance (\(game.coreName))”."
    }
    refresh()
  }

  private func openRetroArch() {
    guard let app = setup.retroArch else { return }
    NSWorkspace.shared.openApplication(at: app, configuration: NSWorkspace.OpenConfiguration())
  }

  private func play(_ info: PatchInfo) async {
    guard let base = Self.scriptBase(), let retroArch = setup.retroArch, let core = setup.core,
          case .ok(let rom) = setup.rom else { return }
    launching = true
    let games = Self.applicationSupport.appendingPathComponent("Games")
    let plan = PlayPlan(
      patch: patch, rom: rom,
      output: games.appendingPathComponent(patch.deletingPathExtension().lastPathComponent + info.resultFileEnding),
      retroArch: retroArch, core: core,
      networkConfig: Self.applicationSupport.appendingPathComponent("retroarch-network.cfg"),
      address: playAddress(patch: info, setup: setup), playerName: info.playerName,
      play: base.running("play.py"), bridge: base.running("../bridge/ra_bizhawk_bridge.py"))
    if await supervisor.play(plan, join: join) { onDone() }   // the tracker shows once the client is connected
  }

  /// Joins as the tracker; nil once connected, else what went wrong.
  private func join(address: String, playerName: String) async -> String? {
    Task { await client.connect(address: address, slotName: playerName, password: nil) }
    for _ in 0..<300 {   // 30 s
      try? await Task.sleep(for: .milliseconds(100))
      switch client.status {
      case .connected: return nil
      case .refused(let message): return message
      default: continue
      }
    }
    client.disconnect()
    return "The room didn't answer. Check the address with your host, then try again."
  }

  // MARK: app-wide

  private static var applicationSupport: URL {
    FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Pallago")
  }

  /// The bundled Python inside an .app, or the dev helper under `swift run`, like the other helpers.
  @MainActor private static func scriptBase() -> HelperConfig? {
    let userDirectory = applicationSupport.appendingPathComponent("Archipelago")
    if let resources = Bundle.main.resourceURL,
       let bundled = HelperConfig.bundled(resources: resources, userDirectory: userDirectory) {
      try? FileManager.default.createDirectory(at: userDirectory, withIntermediateDirectories: true)
      return bundled
    }
    return Bundle.main.bundleURL.pathExtension != "app" ? HelperConfig.development() : nil
  }

  @MainActor private static var observingQuit = false

  /// RetroArch, the bridge and the game client stop when Pallago quits.
  @MainActor private static func stopOnQuit() {
    guard !observingQuit else { return }
    observingQuit = true
    NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { _ in
      MainActor.assumeIsolated { PlaySupervisor.shared.stop() }
    }
  }
}

private extension StepState {
  var isFailed: Bool { if case .failed = self { true } else { false } }
  var label: String {
    switch self {
    case .done: "Done"
    case .running: "In progress"
    case .failed: "Failed"
    case .waiting: "Not done yet"
    }
  }
}
