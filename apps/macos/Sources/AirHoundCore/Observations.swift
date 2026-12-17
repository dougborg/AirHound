import CoreFoundation
import Darwin
import Foundation

public struct Observation: Identifiable, Sendable {
  public internal(set) var id: Int
  public let name: String
  public let medium: String
  public let receiver: String
  public let address: String
  public let rssi: Int?
  /// Common presentation value; measured and estimated storage remain distinct.
  public var signalStrength: Int? { rssi ?? estimatedRSSI }
  public var signal: String { signalStrength.map(String.init) ?? "Unknown" }
  public var signalValidation: String {
    reportedSignalValidated.map { $0 ? "Validated" : "Not validated" } ?? "Not reported"
  }
  public var signalCalibration: String {
    reportedFullCalibration.map {
      $0 ? "Full calibration reported" : "Full calibration not performed"
    }
      ?? "Not reported"
  }
  public var signalQuality: String {
    reportedFullCalibration.map { $0 ? "Full" : "Not fully calibrated" } ?? "Not reported"
  }
  public var signalBasis: String {
    if estimatedRSSI != nil { return "MT7610U mt76 EEPROM formula estimate" }
    return rssi == nil ? "Not reported" : "Reported RSSI"
  }
  public var signalDescription: String {
    guard let signalStrength else { return "Unknown" }
    if estimatedRSSI != nil && rssi == nil {
      return
        "\(signalStrength) dBm — \(signalBasis); \(signalCalibration.lowercased())"
    }
    return "\(signalStrength) dBm"
  }
  public let channel: String
  public let frequency: String
  public let band: String
  public let phy: String
  public var signalSort: Int { signalStrength ?? Int.min }
  public let match: String
  public let alert: String
  public let evidence: [String]
  public let raw: String
  public var metadata: String? = nil
  public var security: String = "Not reported"
  public var advertisedPHY: String = "Not reported"
  // Presentation only. Never substitute an estimate for measured RSSI in stored/exported data.
  public internal(set) var estimatedRSSI: Int? = nil
  public internal(set) var reportedSignalValidated: Bool? = nil
  public internal(set) var reportedFullCalibration: Bool? = nil
}

public struct Recording: Sendable {
  public let revision = UUID()
  public let observations: [Observation]
  public let ignoredRecords: Int
  public static let byteLimit = 8 * 1024 * 1024
  public static let rowLimit = 10_000

  /// Reads an exported hostd stream, preserving unknown/evolving payload fields in raw JSON.
  /// Runtime events are not mistaken for observations or applied as current live state.
  public static func decode(_ data: Data, metadata: [Int: JSONValue] = [:]) throws -> Self {
    guard data.count <= byteLimit else { throw ModelError.invalid("Recording exceeds 8 MiB") }
    guard let string = String(data: data, encoding: .utf8) else {
      throw ModelError.invalid("Recording is not UTF-8")
    }
    var rows: [Observation] = []
    var ignored = 0
    for (lineNumber, line) in string.split(separator: "\n").enumerated() {
      guard line.utf8.count <= 256 * 1024 else {
        throw ModelError.invalid("Record \(lineNumber + 1) exceeds 256 KiB")
      }
      guard let object = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any],
        let type = object["type"] as? String
      else { throw ModelError.invalid("Record \(lineNumber + 1) has no event type") }
      guard
        [
          "wifi_observation", "ble_observation", "external_wifi_observation",
          "ble_packet_observation", "wifi_packet_observation", "cellular_observation",
        ].contains(type)
      else {
        ignored += 1
        continue
      }
      guard rows.count < rowLimit else {
        throw ModelError.invalid("Recording exceeds 10,000 observations")
      }
      if type == "cellular_observation" {
        let cell = object["observation"] as? [String: Any] ?? [:]
        let source = object["session_source"] as? [String: Any] ?? [:]
        let plmn = [cell["mcc"] as? String, cell["mnc"] as? String].compactMap { $0 }.joined(
          separator: "-")
        let eci = (cell["eci"] as? Int).map(String.init)
        let pci = (cell["pci"] as? Int).map(String.init) ?? "Unknown"
        let pretty = try JSONSerialization.data(
          withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
        rows.append(
          Observation(
            id: lineNumber, name: plmn.isEmpty ? "LTE PCI \(pci)" : "LTE \(plmn)",
            medium: "Cellular",
            receiver: source["receiver_id"] as? String ?? "Not reported",
            address: eci.map { "ECI \($0)" } ?? "PCI \(pci)", rssi: cell["rssi_dbm"] as? Int,
            channel: (cell["earfcn"] as? Int).map { "EARFCN \($0)" } ?? "Not reported",
            frequency: "Not reported", band: "LTE", phy: "Not reported", match: "Not evaluated",
            alert: "Not evaluated", evidence: [], raw: String(decoding: pretty, as: UTF8.self)))
        continue
      }
      let projected: [String: Any]
      if let value = metadata[lineNumber] {
        projected = try JSONSerialization.jsonObject(with: value.data()) as? [String: Any] ?? [:]
      } else {
        projected = [:]
      }
      let projectionText =
        projected.isEmpty
        ? nil
        : String(
          decoding: try JSONSerialization.data(
            withJSONObject: projected, options: [.prettyPrinted, .sortedKeys]), as: UTF8.self)
      let wifi = projected["wifi"] as? [String: Any] ?? [:]
      let reportedSecurity = object["security"] as? String
      let advertisedModes = wifi["advertised_phy_modes"] as? [String] ?? []
      let detection = object["detection"] as? [String: Any] ?? [:]
      let source = object["session_source"] as? [String: Any] ?? [:]
      // Real hostd detection uses sig/rules, while the illustrative fixture uses evidence.
      // Keep the complete detection object rather than reducing structured proof to labels.
      let evidence: [Any] = detection.isEmpty ? [] : [detection]
      let matched =
        detection["matched"] as? Bool == true || !(detection["sig"] as? [Any] ?? []).isEmpty
        || ["suppressed", "watchlist", "rule", "match"].contains(
          detection["alert"] as? String ?? "")
        || !(detection["rules"] as? [Any] ?? []).isEmpty
        || !(object["match"] as? [Any] ?? []).isEmpty
      let advertisement = object["advertisement"] as? [String: Any] ?? [:]
      let isExternal = type == "external_wifi_observation"
      let signal =
        isExternal
        ? (reportedBoolean(object["rssi_validated"]) == true
          ? boundedInteger(object["rssi_dbm"]) : nil)
        : (advertisement["rssi_available"] as? Bool == false ? nil : object["rssi"] as? Int)
      let externalName = (object["ssid_bytes"] as? [UInt8]).flatMap {
        String(bytes: $0, encoding: .utf8)
      }
      let address = ["mac", "address", "bssid", "peripheral_id"]
        .compactMap { object[$0] as? String }.first { !$0.isEmpty }
      let name =
        [object["ssid"] as? String, object["name"] as? String, externalName]
        .compactMap { $0 }.first { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        ?? address ?? "Unnamed observation"
      let pretty = try JSONSerialization.data(
        withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
      // Native WiFi ch=0 means unavailable; BLE data channel 0 is valid.
      let channelNumber: Int?
      if let nativeChannel = object["ch"] as? Int {
        channelNumber = nativeChannel == 0 ? nil : nativeChannel
      } else {
        channelNumber = object["receive_channel"] as? Int ?? object["channel"] as? Int
      }
      let channel: String
      if let channelNumber {
        channel = String(channelNumber)
      } else if type == "ble_observation",
        let configured = boundedInteger(object["configured_scan_channel"], in: 37...39)
      {
        channel = "\(configured) (configured)"
      } else {
        channel = "Not reported"
      }
      rows.append(
        Observation(
          id: lineNumber,
          name: name, medium: type.hasPrefix("ble_") ? "Bluetooth" : "Wi-Fi",
          receiver: source["receiver_id"] as? String ?? object["source_id"] as? String
            ?? "Not reported",
          address: address ?? "Not reported", rssi: signal,
          channel: channel,
          frequency: (object["frequency_mhz"] as? Int ?? projected["frequency_mhz"] as? Int).map {
            "\($0) MHz"
              + ((projected["frequency_basis"] as? String)?.hasPrefix("derived_") == true
                ? " (derived)" : "")
          } ?? "Not reported",
          band: object["band"] as? String ?? projected["band"] as? String ?? "Not reported",
          phy: object["phy"] as? String ?? projected["phy"] as? String ?? "Not reported",
          match: matched ? "Match" : (detection.isEmpty ? "Not evaluated" : "—"),
          alert: detection["alert"] as? String ?? "Not reported",
          evidence: try evidence.map { item in
            String(
              decoding: try JSONSerialization.data(
                withJSONObject: item, options: [.prettyPrinted, .sortedKeys, .fragmentsAllowed]),
              as: UTF8.self)
          }, raw: String(decoding: pretty, as: UTF8.self), metadata: projectionText,
          security: reportedSecurity ?? "Not reported",
          advertisedPHY: advertisedModes.isEmpty
            ? "Not reported" : advertisedModes.joined(separator: ", "),
          estimatedRSSI: alfaEstimate(object),
          reportedSignalValidated: type == "external_wifi_observation"
            ? reportedBoolean(object["rssi_validated"]) : nil,
          reportedFullCalibration: type == "external_wifi_observation"
            ? reportedBoolean(object["full_calibration"]) : nil))
    }
    return Recording(observations: rows, ignoredRecords: ignored)
  }

  private static func boundedInteger(_ value: Any?, in range: ClosedRange<Int> = -128...127)
    -> Int?
  {
    guard let n = value as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID(),
      ["c", "s", "i", "l", "q", "C", "S", "I", "L", "Q"].contains(String(cString: n.objCType)),
      let value = Int(n.stringValue)
    else { return nil }
    return range.contains(value) ? value : nil
  }

  private static func reportedBoolean(_ value: Any?) -> Bool? {
    guard let n = value as? NSNumber, CFGetTypeID(n) == CFBooleanGetTypeID() else { return nil }
    return n.boolValue
  }

  /// Imported JSON is untrusted. Accept only the producer's explicit current
  /// provenance contract; missing/unknown/malformed fields remain unknown.
  private static func alfaEstimate(_ object: [String: Any]) -> Int? {
    func isFalse(_ value: Any?) -> Bool {
      guard let n = value as? NSNumber, CFGetTypeID(n) == CFBooleanGetTypeID() else { return false }
      return !n.boolValue
    }
    guard object["type"] as? String == "external_wifi_observation",
      object["source"] as? String == "mt7610u-lab",
      boundedInteger(object["schema_version"]) == 1,
      object["rssi_estimate_basis"] as? String == "mt76_eeprom_formula",
      object["rssi_dbm"] is NSNull,
      isFalse(object["rssi_validated"]), isFalse(object["full_calibration"]),
      let value = boundedInteger(object["estimated_rssi_dbm"]), (-128...127).contains(value)
    else { return nil }
    let normalized = [
      "signal_strength_dbm", "signal_strength_validation", "signal_strength_calibration",
      "signal_strength_basis",
    ]
    if normalized.contains(where: { object[$0] != nil }) {
      guard boundedInteger(object["signal_strength_dbm"]) == value,
        object["signal_strength_validation"] as? String == "unvalidated",
        object["signal_strength_calibration"] as? String == "not_fully_calibrated",
        object["signal_strength_basis"] as? String == "mt76_eeprom_formula"
      else { return nil }
    }
    return value
  }

  public static func load(_ url: URL) throws -> Self {
    // Check the opened descriptor, not a pathname that could change before open.
    let descriptor = open(url.path, O_RDONLY | O_NONBLOCK | O_CLOEXEC)
    guard descriptor >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
    let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    defer { try? handle.close() }
    var metadata = stat()
    guard fstat(descriptor, &metadata) == 0 else {
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
    }
    guard metadata.st_mode & S_IFMT == S_IFREG else {
      throw ModelError.invalid("Choose a regular NDJSON file, not a directory, pipe or device")
    }
    guard metadata.st_size <= byteLimit else { throw ModelError.invalid("Recording exceeds 8 MiB") }
    let bytes = try handle.read(upToCount: byteLimit + 1) ?? Data()
    return try decode(bytes)
  }
}
