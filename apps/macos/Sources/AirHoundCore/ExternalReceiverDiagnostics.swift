import Foundation

/// A bounded presentation of backend-validated diagnostics, never opaque helper text.
/// Missing failure reports do not establish successful hardware cleanup.
enum ExternalReceiverDiagnostics {
  static func describe(_ event: JSONValue?) -> String {
    let invalid = event?["diagnostics_invalid"] == .bool(true)
    guard case .object(let report) = event?["diagnostics_v1"] else {
      return invalid
        ? "An invalid receiver diagnostic report was observed. No retained diagnostic details are available."
        : "Receiver diagnostic details were not reported."
    }
    let heading =
      invalid
      ? "Retained receiver diagnostics (an invalid report was observed):"
      : "Last reported receiver diagnostics:"
    return heading + "\n" + failure(report["last_failure"], label: "Primary failure")
      + "\n" + failure(report["last_cleanup_failure"], label: "Cleanup failure")
      + "\nNo reported cleanup failure does not verify radio cleanup."
  }

  private static func failure(_ value: JSONValue?, label: String) -> String {
    guard let value, value != .null else { return "\(label): not reported." }
    guard case .object = value else { return "\(label): unsupported diagnostic format." }
    let operation = token(
      value["operation"],
      allowed: [
        "initialize", "receive", "pause_shutdown", "recovery_shutdown", "stop_shutdown",
      ])
    let kind = token(value["kind"], allowed: ["mcu_timeout", "usb", "mcu_exchange", "other"])
    var parts = ["\(label): \(operation ?? "unknown operation") / \(kind ?? "unknown failure")"]
    if let stage = token(
      value["preparation_stage"],
      allowed: [
        "firmware_load", "initialize_channel", "initial_retune",
      ])
    {
      parts.append("preparation: \(stage)")
    }
    if let stage = token(
      value["retune_stage"],
      allowed: [
        "validate_channel", "disable_mac", "disable_automatic_response", "disable_beacon",
        "enable_rx_drain", "wait_mac_idle", "drain_old_channel", "disable_dma", "wait_dma_idle",
        "configure_channel", "enable_passive_rx",
      ])
    {
      parts.append("retune: \(stage)")
    }
    if let usb = token(
      value["usb_error"],
      allowed: [
        "io", "invalid_param", "access", "no_device", "not_found", "busy", "timeout", "overflow",
        "pipe", "interrupted", "no_mem", "not_supported", "bad_descriptor", "other",
      ])
    {
      parts.append("USB: \(usb)")
    }
    if let command = number(value["mcu_command"], maximum: 127) {
      parts.append("MCU command: \(command)")
    }
    if let sequence = number(value["mcu_sequence"], maximum: 15) {
      parts.append("MCU sequence: \(sequence)")
    }
    if let drain = token(value["drain_failure"], allowed: ["elapsed_budget", "transfer_budget"]) {
      parts.append("drain: \(drain)")
    }
    if let reason = token(
      value["register_poll"]?["reason"],
      allowed: [
        "register_unavailable", "register_busy",
      ])
    {
      parts.append("register poll: \(reason)")
      for key in ["register", "mask", "last_value"] {
        if let number = number(value["register_poll"]?[key], maximum: UInt64(UInt32.max)) {
          parts.append("\(key.replacingOccurrences(of: "_", with: " ")): \(number)")
        }
      }
    }
    return parts.joined(separator: " · ") + "."
  }

  private static func token(_ value: JSONValue?, allowed: Set<String>) -> String? {
    guard let text = value?.string, allowed.contains(text) else { return nil }
    return text.replacingOccurrences(of: "_", with: " ")
  }

  private static func number(_ value: JSONValue?, maximum: UInt64) -> UInt64? {
    let number: UInt64
    switch value {
    case .integer(let value) where value >= 0: number = UInt64(value)
    case .unsigned(let value): number = value
    default: return nil
    }
    return number <= maximum ? number : nil
  }
}
