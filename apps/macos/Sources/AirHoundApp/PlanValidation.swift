import AirHoundCore
import Foundation

struct PlanValidation {
  let details: String
  let coverage: Coverage?

  init(_ value: JSONValue) throws {
    details = String(decoding: try value.data(pretty: true), as: UTF8.self)
    // Older backends and plans without live BLE have no coverage summary.
    coverage = try? JSONDecoder().decode(
      Coverage.self, from: (value["planned_ble_coverage"] ?? .null).data())
  }

  struct Coverage: Decodable {
    let channels: [Channel]
    let automatic: [String]
    let unknown: [String]

    struct Channel: Decodable {
      let channel: Int
      let fixed: [String]
      let rotating: [String]
      let gap: Bool
      let overlap: Bool

      var summary: String {
        if gap { return "Gap · No assignment" }
        var parts = [String]()
        if overlap { parts.append("Overlap") }
        if !fixed.isEmpty { parts.append("Fixed " + fixed.joined(separator: ", ")) }
        if !rotating.isEmpty { parts.append("Rotating " + rotating.joined(separator: ", ")) }
        return parts.joined(separator: " · ")
      }
    }
  }
}
