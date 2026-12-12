import Foundation

public struct ReceiverStatus: Identifiable {
  public let id: String
  public let phases: String
  public let detail: String
  public let recovery: String
  public let hostDrops: String
  public let producerDrops: String
  public let metricsDescription: String
  public let retainedDiagnostics: String?

  public static func decode(
    _ capture: JSONValue?, sourceEvents: [String: JSONValue], catchingUp: Bool = false
  ) -> [Self] {
    guard case .array(let receivers) = capture?["receiver_health"]?["receivers"] else { return [] }
    return receivers.compactMap { receiver in
      guard let id = receiver["id"]?.string else { return nil }
      let scanners = ["wifi", "ble", "cellular"].compactMap { name -> String? in
        guard let state = receiver["scanners"]?[name]?["state"]?.string, state != "disabled" else {
          return nil
        }
        return
          "\(name == "wifi" ? "Wi-Fi" : (name == "cellular" ? "Cellular" : "Bluetooth")): \(state.replacingOccurrences(of: "_", with: " "))"
      }
      let reasons = ["wifi", "ble", "cellular"].compactMap {
        receiver["scanners"]?[$0]?["reason"]?.string
      }
      // Flipper health carries the latest backend-owned cumulative counters,
      // even when its bounded observation queue cannot publish a status event.
      // Do not combine this snapshot with a cached event from an older generation.
      let isFlipper = receiver["receiver"]?["backend"]?.string == "flipper_marauder"
      let event = isFlipper ? receiver["receiver"]?["bridge_status"] : sourceEvents[id]
      let hostDrops = metric(event?["host_dropped_observations"] ?? event?["host_dropped_packets"])
      let recovery = metric(event?["reconnect_attempts"])
      let producerDrops = metric(event?["producer_dropped_observations"])
      let metrics: String
      if isFlipper {
        let producer = event?["producer_last_report"]
        metrics =
          "Host dropped observations: \(hostDrops)"
          + " · UART dropped bytes: \(metric(producer?["uart_dropped_bytes"]))"
          + " · UART errors: \(metric(producer?["uart_error_events"]))"
          + " · RPC dropped messages: \(metric(producer?["rpc_dropped_messages"]))"
          + " · RF loss: Unknown"
      } else {
        metrics =
          "Recovery attempts: \(recovery) · Host drops: \(hostDrops) · Producer drops: \(producerDrops)"
      }
      return Self(
        id: id, phases: scanners.joined(separator: " · "),
        detail: Array(NSOrderedSet(array: reasons.filter { $0 != "not_assigned" }.map(explanation)))
          .compactMap { $0 as? String }.joined(separator: " · "),
        recovery: recovery, hostDrops: hostDrops, producerDrops: producerDrops,
        metricsDescription: metrics,
        retainedDiagnostics: receiver["receiver"]?["backend"]?.string == "mt7610u_companion"
          || event?["type"]?.string == "external_scanner_status"
          ? (catchingUp
            ? "Loading retained receiver diagnostics…"
            : ExternalReceiverDiagnostics.describe(event)) : nil)
    }
  }
  private static func explanation(_ reason: String) -> String {
    switch reason {
    case "receiver_helper_incompatible":
      return
        "The selected capture helper is incompatible. Update the helper bundle and select its paths in this saved setup."
    case "serial_no_valid_records":
      return
        "No valid AirHound records arrived before the serial timeout. Check device power, firmware and baud rate. This does not establish whether UART bytes arrived."
    case "serial_transport_failed":
      return
        "The serial connection failed. Check the cable, selected port and whether another application owns the device."
    case "external_receiver_failed":
      return
        "The external receiver failed. Review its retained diagnostics, USB connection and helper configuration before retrying."
    case "receiver_task_failed":
      return "The receiver stopped unexpectedly. Review its diagnostics before retrying."
    default:
      return reason.replacingOccurrences(of: "_", with: " ")
    }
  }
  private static func metric(_ value: JSONValue?) -> String {
    switch value {
    case .integer(let v): return String(v)
    case .unsigned(let v): return String(v)
    default: return "Not reported"
    }
  }
}
