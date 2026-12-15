import Darwin
import Foundation

public struct WigleExportReport: Decodable, Sendable {
  public let recordsExamined: UInt64
  public let exportedWifi: UInt64
  public let exportedBle: UInt64
  public let skipped: [String: UInt64]
  enum CodingKeys: String, CodingKey {
    case recordsExamined = "records_examined"
    case exportedWifi = "exported_wifi"
    case exportedBle = "exported_ble"
    case skipped
  }
  public var summary: String {
    "Examined \(recordsExamined) records; exported \(exportedWifi) Wi-Fi and \(exportedBle) Bluetooth rows."
  }
  public var skipSummary: String {
    skipped.sorted { $0.key < $1.key }.map { "\($0.key): \($0.value)" }.joined(separator: "\n")
  }
}

extension StoredRun {
  public var canExportWigle: Bool {
    mode == "live" && ["finished", "failed"].contains(state) && endedAtUs != nil
  }
}

public enum WigleExport {
  public static let privacyNotice =
    "This local CSV contains wireless identifiers and precise receiver locations. Nothing is uploaded to WiGLE. Review the file and skipped-record report before sharing it."
  /// Convenience check only; Rust publishes without replacing an existing path,
  /// including one created after this check.
  public static func validateNewDestination(_ url: URL) throws {
    guard url.isFileURL else { throw ModelError.invalid("Choose a local CSV destination.") }
    var info = stat()
    let result = url.path.withCString { lstat($0, &info) }
    guard result != 0, errno == ENOENT else {
      throw ModelError.invalid(
        "Choose a new filename. Existing files and symlinks are never overwritten.")
    }
  }
}
