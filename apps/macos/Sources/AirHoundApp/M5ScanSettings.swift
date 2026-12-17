import AirHoundCore
import SwiftUI

enum M5ScanMode: Hashable {
  case listen, automatic
  case fixed(Int64)
  case rotating, coordinated, custom

  init(_ value: JSONValue?) {
    switch value {
    case nil, .null: self = .listen
    case Self.automatic.plan: self = .automatic
    case Self.coordinated.plan: self = .coordinated
    default:
      if case .integer(let channel) = value?["channel"], (37...39).contains(channel),
        value == Self.fixed(channel).plan
      {
        self = .fixed(channel)
      } else if case .object(let fields) = value, fields.count == 3,
        fields["mode"] == .string("rotating"),
        Self.text(fields["channels"], channels: true) != nil,
        Self.text(fields["dwell_ms"], channels: false) != nil
      {
        self = .rotating
      } else {
        self = .custom
      }
    }
  }

  var plan: JSONValue? {
    switch self {
    case .listen, .custom: return nil
    case .automatic: return .object(["mode": .string("automatic")])
    case .fixed(let channel):
      return .object(["mode": .string("fixed"), "channel": .integer(channel)])
    case .rotating:
      return .object([
        "mode": .string("rotating"),
        "channels": .array([.integer(37), .integer(38), .integer(39)]),
        "dwell_ms": .integer(1000),
      ])
    case .coordinated: return .object(["mode": .string("coordinated")])
    }
  }

  // Keep partial input in the plan so validation never sees a previous, valid value.
  static func text(_ value: JSONValue?, channels: Bool) -> String? {
    if case .string(let text) = value { return text }
    if !channels, case .integer(let n) = value { return String(n) }
    guard channels, case .array(let entries) = value else { return nil }
    var parts: [String] = []
    for entry in entries {
      guard case .integer(let n) = entry else { return nil }
      parts.append(String(n))
    }
    return parts.joined(separator: ", ")
  }

  static func input(_ text: String, channels: Bool) -> JSONValue {
    if !channels { return Int64(text).map(JSONValue.integer) ?? .string(text) }
    let parts = text.split(separator: ",", omittingEmptySubsequences: false)
    let numbers = parts.compactMap { Int64($0.trimmingCharacters(in: .whitespaces)) }
    return numbers.count == parts.count ? .array(numbers.map(JSONValue.integer)) : .string(text)
  }
}

extension SessionModel {
  func setM5Rotation(id: String, field: String, text: String) {
    guard let receiver = plannedReceivers.first(where: { $0.id == id }),
      receiver.kind == "airhound_serial", M5ScanMode(receiver.source["ble_scan"]) == .rotating,
      case .object(var scan) = receiver.source["ble_scan"]
    else { return }
    scan[field] = M5ScanMode.input(text, channels: field == "channels")
    planSourceField(id: id, field: "ble_scan", value: .object(scan))
  }
}

struct M5ScanSettings: View {
  @ObservedObject var session: SessionModel
  let receiver: PlanReceiver

  var body: some View {
    let mode = M5ScanMode(receiver.source["ble_scan"])
    Picker(
      "M5 BLE scan",
      selection: Binding(
        get: { mode },
        set: {
          guard $0 != mode, $0 != .custom else { return }
          session.planSourceField(id: receiver.id, field: "ble_scan", value: $0.plan)
        })
    ) {
      Text("Listen only").tag(M5ScanMode.listen)
      Text("Automatic").tag(M5ScanMode.automatic)
      ForEach(37...39, id: \.self) { channel in
        Text("Fixed · \(channel)").tag(M5ScanMode.fixed(Int64(channel)))
      }
      Text("Rotating").tag(M5ScanMode.rotating)
      Text("Coordinated").tag(M5ScanMode.coordinated)
      if mode == .custom { Text("Advanced JSON").tag(M5ScanMode.custom) }
    }
    if mode == .rotating {
      TextField("Channel order", text: rotation("channels"))
      TextField("Dwell (ms)", text: rotation("dwell_ms"))
    }
    Group {
      switch mode {
      case .listen: Text("Leaves device settings unchanged. Use this with older firmware.")
      case .automatic: Text("Asks compatible firmware to resume automatic channel selection.")
      case .fixed: Text("Asks compatible firmware to stay on the selected advertising channel.")
      case .rotating:
        Text(
          "Enter two or three distinct channels from 37, 38, 39 in scan order. Dwell is 250–60000 ms per channel."
        )
      case .coordinated:
        Text("The backend divides remaining advertising channels among coordinated M5 receivers.")
      case .custom: Text("Review this scan plan in Advanced JSON. Choosing a mode replaces it.")
      }
    }.font(.caption).foregroundStyle(.secondary)
  }

  private func rotation(_ field: String) -> Binding<String> {
    Binding(
      get: {
        M5ScanMode.text(receiver.source["ble_scan"]?[field], channels: field == "channels") ?? ""
      },
      set: { session.setM5Rotation(id: receiver.id, field: field, text: $0) })
  }
}
