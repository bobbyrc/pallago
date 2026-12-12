import Foundation

/// What a patch file says about itself, as `helper/play.py info` reports it.
public struct PatchInfo: Decodable, Equatable, Sendable {
  public var game: String
  public var playerName: String
  public var server: String
  public var baseChecksum: String
  public var resultFileEnding: String

  enum CodingKeys: String, CodingKey {
    case game, server
    case playerName = "player_name", baseChecksum = "base_checksum", resultFileEnding = "result_file_ending"
  }

  public init(game: String, playerName: String, server: String = "", baseChecksum: String = "", resultFileEnding: String = "") {
    self.game = game
    self.playerName = playerName
    self.server = server
    self.baseChecksum = baseChecksum
    self.resultFileEnding = resultFileEnding
  }
}

/// A game Pallago can start: which RetroArch core runs it.
public struct PlayGame: Equatable, Sendable {
  public var coreFile: String   // the core's file name in RetroArch's cores folder
  public var coreName: String   // what the player sees

  /// shortcut: Emerald only; other games on the BizHawk path need the bridge's memory map for their console first.
  public static let supported: [String: PlayGame] = [
    "Pokemon Emerald": PlayGame(coreFile: "mgba_libretro.dylib", coreName: "mGBA"),
  ]
}

/// Where RetroArch and its cores live. File checks go through `fileExists`, so tests can fake the disk.
public struct RetroArchPaths: Sendable {
  public var home: URL
  public var fileExists: @Sendable (String) -> Bool

  public init(home: URL = FileManager.default.homeDirectoryForCurrentUser,
              fileExists: @escaping @Sendable (String) -> Bool = { FileManager.default.fileExists(atPath: $0) }) {
    self.home = home
    self.fileExists = fileExists
  }

  /// The app the player chose, else the usual install places.
  public func retroArch(chosen: String?) -> URL? {
    let candidates: [String?] = [chosen, "/Applications/RetroArch.app", home.appendingPathComponent("Applications/RetroArch.app").path]
    return candidates.compactMap { $0 }.map { URL(fileURLWithPath: $0) }
      .first { fileExists(Self.executable(of: $0).path) }
  }

  /// Where RetroArch's own core downloader puts cores (its default `libretro_directory`).
  public var coresDirectory: URL { home.appendingPathComponent("Library/Application Support/RetroArch/cores") }

  public func core(_ game: PlayGame) -> URL? {
    let url = coresDirectory.appendingPathComponent(game.coreFile)
    return fileExists(url.path) ? url : nil
  }

  /// Downloads the core into RetroArch's cores folder, as RetroArch's own core downloader would.
  public func installCore(_ game: PlayGame) async throws {
    let (zip, response) = try await URLSession.shared.download(from: Self.coreDownload(game))
    defer { try? FileManager.default.removeItem(at: zip) }
    guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
    try FileManager.default.createDirectory(at: coresDirectory, withIntermediateDirectories: true)
    let ditto = Process()
    ditto.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
    ditto.arguments = ["-x", "-k", zip.path, coresDirectory.path]
    try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
      ditto.terminationHandler = { $0.terminationStatus == 0 ? done.resume() : done.resume(throwing: URLError(.cannotDecodeContentData)) }
      do { try ditto.run() } catch { done.resume(throwing: error) }
    }
    guard core(game) != nil else { throw URLError(.fileDoesNotExist) }
  }

  public static func executable(of app: URL) -> URL { app.appendingPathComponent("Contents/MacOS/RetroArch") }

  /// The same zip RetroArch's core downloader fetches for this Mac.
  public static func coreDownload(_ game: PlayGame) -> URL {
    #if arch(arm64)
    let arch = "arm64"
    #else
    let arch = "x86_64"
    #endif
    return URL(string: "https://buildbot.libretro.com/nightly/apple/osx/\(arch)/latest/\(game.coreFile).zip")!
  }
}

public enum RomCheck: Equatable, Sendable { case none, checking, ok(URL), wrong(String) }

/// What the checklist knows so far. The view fills it in; `playChecklist` turns it into rows.
public struct PlaySetup: Equatable, Sendable {
  public var retroArch: URL?
  public var core: URL?
  public var rom: RomCheck = .none
  public var roomAddress = ""   // only asked for when the patch file has none
  public init() {}
}

public struct ChecklistItem: Equatable, Sendable, Identifiable {
  public enum Row: Equatable, Sendable { case unsupported, roomAddress, retroArch, core, rom }
  public var row: Row
  public var done: Bool
  public var title: String
  public var detail: String
  public var id: Row { row }
}

/// Only what this game needs, in the order the player fixes them.
public func playChecklist(patch: PatchInfo, setup: PlaySetup) -> [ChecklistItem] {
  guard let game = PlayGame.supported[patch.game] else {
    return [ChecklistItem(row: .unsupported, done: false, title: "Pallago can't start \(patch.game) yet",
                          detail: "You can still join the room to follow your checks.")]
  }
  var items: [ChecklistItem] = []
  if patch.server.isEmpty {
    let address = setup.roomAddress.trimmingCharacters(in: .whitespaces)
    items.append(ChecklistItem(row: .roomAddress, done: !address.isEmpty, title: "Room address",
                               detail: "Your host can tell you this, for example archipelago.gg:38281."))
  }
  items.append(ChecklistItem(row: .retroArch, done: setup.retroArch != nil, title: "RetroArch",
                             detail: setup.retroArch == nil ? "The emulator that runs the game. It's free." : "Found"))
  items.append(ChecklistItem(row: .core, done: setup.core != nil, title: "\(game.coreName) for RetroArch",
                             detail: setup.core == nil ? "The part of RetroArch that plays Game Boy Advance games." : "Installed"))
  let rom: (Bool, String) = switch setup.rom {
  case .none: (false, "Your own copy of the game. Pallago asks once and remembers it.")
  case .checking: (false, "Checking…")
  case .ok(let url): (true, url.lastPathComponent)
  case .wrong(let message): (false, message)
  }
  items.append(ChecklistItem(row: .rom, done: rom.0, title: "Your \(patch.game) ROM", detail: rom.1))
  return items
}

public func canPlay(_ items: [ChecklistItem]) -> Bool { !items.isEmpty && items.allSatisfy(\.done) }

/// The room the game client and tracker join: the patch's own, else what the player typed.
public func playAddress(patch: PatchInfo, setup: PlaySetup) -> String {
  patch.server.isEmpty ? setup.roomAddress.trimmingCharacters(in: .whitespaces) : patch.server
}
