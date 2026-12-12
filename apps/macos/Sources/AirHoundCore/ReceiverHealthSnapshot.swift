import Foundation

/// Run-scoped receiver presentation. A present snapshot field is authoritative,
/// including empty or malformed values; never merge it with replayed history.
public struct ReceiverHealthSnapshot {
  public private(set) var health: JSONValue?
  public private(set) var sourceEvents: [String: JSONValue] = [:]
  public private(set) var catchingUp = false
  private var runID: String?
  private var cursor: Int64 = 0
  private var direct = false

  public init() {}

  public mutating func refresh(
    capture: JSONValue?,
    read: (String, Int64, Int) async throws -> RecordPage
  ) async throws {
    let envelope = capture?["active"] == .bool(true) ? capture : capture?["last"]
    guard let id = envelope?["run_id"]?.string else {
      self = Self()
      return
    }
    let hasSnapshot = envelope?["receiver_summaries"] != nil
    if runID != id || direct != hasSnapshot {
      self = Self()
      runID = id
    }
    direct = hasSnapshot
    if hasSnapshot {
      health = envelope?["receiver_health"]
      if case .object(let summaries) = envelope?["receiver_summaries"] {
        sourceEvents = summaries
      } else {
        sourceEvents = [:]
      }
      catchingUp = false
      return
    }
    let events = try await read(id, cursor, 500)
    for record in events.records {
      if ["external_scanner_status", "ble_source_status"].contains(record.kind) {
        sourceEvents[record.sourceID] = record.payload
      } else if record.kind == "scanner_health" {
        health = record.payload
      }
    }
    cursor = events.nextAfter
    catchingUp = events.hasMore
    if let current = envelope?["receiver_health"] { health = current }
  }
}
