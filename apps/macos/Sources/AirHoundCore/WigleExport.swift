import Darwin
import Foundation

public struct WigleExportReport: Decodable, Sendable {
  public let recordsExamined: UInt64
  public let exportedWifi: UInt64
  public let exportedBle: UInt64
  public let exportedEstimatedWifi: UInt64
  public let skipped: [String: UInt64]
  enum CodingKeys: String, CodingKey {
    case recordsExamined = "records_examined"
    case exportedWifi = "exported_wifi"
    case exportedBle = "exported_ble"
    case exportedEstimatedWifi = "exported_estimated_wifi"
    case skipped
  }
  public init(from decoder: Decoder) throws {
    let values = try decoder.container(keyedBy: CodingKeys.self)
    recordsExamined = try values.decode(UInt64.self, forKey: .recordsExamined)
    exportedWifi = try values.decode(UInt64.self, forKey: .exportedWifi)
    exportedBle = try values.decode(UInt64.self, forKey: .exportedBle)
    exportedEstimatedWifi =
      try values.decodeIfPresent(UInt64.self, forKey: .exportedEstimatedWifi) ?? 0
    skipped = try values.decode([String: UInt64].self, forKey: .skipped)
    guard exportedEstimatedWifi <= exportedWifi else {
      throw DecodingError.dataCorruptedError(
        forKey: .exportedEstimatedWifi, in: values,
        debugDescription: "Estimated Wi-Fi rows exceed exported Wi-Fi rows")
    }
  }
  public var summary: String {
    let totals =
      "Examined \(recordsExamined) records; exported \(exportedWifi) Wi-Fi and \(exportedBle) Bluetooth rows."
    return exportedEstimatedWifi == 0
      ? totals : totals + " \(exportedEstimatedWifi) Wi-Fi rows use estimated signal strength."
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
