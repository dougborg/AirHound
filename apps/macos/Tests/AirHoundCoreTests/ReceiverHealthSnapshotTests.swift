import XCTest

@testable import AirHoundCore

final class ReceiverHealthSnapshotTests: XCTestCase {
  private func value(_ text: String) throws -> JSONValue {
    try JSONDecoder().decode(JSONValue.self, from: Data(text.utf8))
  }
  private func page(_ text: String) throws -> RecordPage {
    try JSONDecoder().decode(RecordPage.self, from: Data(text.utf8))
  }
  func testActiveAndTerminalSnapshotsNeverReadHistory() async throws {
    var snapshot = ReceiverHealthSnapshot()
    let active = try value(
      #"{"active":true,"run_id":"A","receiver_health":{"receivers":[]},"receiver_summaries":{"radio":{"type":"external_scanner_status","host_dropped_observations":3}}}"#
    )
    try await snapshot.refresh(capture: active) { _, _, _ in
      XCTFail("Direct snapshot must not read observation history")
      throw NSError(domain: "unexpected read", code: 1)
    }
    XCTAssertEqual(snapshot.sourceEvents["radio"]?["host_dropped_observations"], .integer(3))
    let failed = try value(
      #"{"active":false,"last":{"run_id":"A","state":"failed","receiver_health":{"receivers":[{"id":"radio","receiver":{"backend":"mt7610u_companion"},"scanners":{"wifi":{"state":"unavailable","reason":"external_receiver_failed"}}}]},"receiver_summaries":{"radio":{"type":"external_scanner_status","diagnostics_v1":{"last_failure":{"operation":"receive","kind":"usb"},"last_cleanup_failure":null}}}}}"#
    )
    try await snapshot.refresh(capture: failed) { _, _, _ in
      XCTFail("Terminal snapshot must not read observation history")
      throw NSError(domain: "unexpected read", code: 1)
    }
    let rows = ReceiverStatus.decode(
      .object(["receiver_health": snapshot.health ?? .null]), sourceEvents: snapshot.sourceEvents)
    XCTAssertEqual(rows.first?.phases, "Wi-Fi: unavailable")
    XCTAssertTrue(rows.first?.retainedDiagnostics?.contains("receive / usb") == true)
    XCTAssertFalse(snapshot.catchingUp)
  }
  func testChangedRunEmptyNullAndAbsentRunClearState() async throws {
    var snapshot = ReceiverHealthSnapshot()
    for text in [
      #"{"active":true,"run_id":"A","receiver_health":{"old":true},"receiver_summaries":{"same":{"type":"external_scanner_status"}}}"#,
      #"{"active":true,"run_id":"B","receiver_summaries":{}}"#,
      #"{"active":true,"run_id":"B","receiver_summaries":null}"#,
      #"{"active":false,"last":null}"#,
    ] {
      try await snapshot.refresh(capture: value(text)) { _, _, _ in
        XCTFail("Present snapshot or no run must not replay")
        throw NSError(domain: "unexpected read", code: 1)
      }
      if !text.contains(#""run_id":"A""#) {
        XCTAssertNil(snapshot.health)
        XCTAssertTrue(snapshot.sourceEvents.isEmpty)
      }
    }
  }
  func testLegacyCatchupDoesNotClaimDiagnosticsWereNotReported() throws {
    let health = try value(
      #"{"receiver_health":{"receivers":[{"id":"same","receiver":{"backend":"mt7610u_companion"},"scanners":{"wifi":{"state":"running"}}}]}}"#
    )
    let rows = ReceiverStatus.decode(health, sourceEvents: [:], catchingUp: true)
    XCTAssertEqual(rows.first?.retainedDiagnostics, "Loading retained receiver diagnostics…")
  }
  func testChangedLegacyRunReadFailureClearsPreviousSnapshot() async throws {
    var snapshot = ReceiverHealthSnapshot()
    try await snapshot.refresh(
      capture: value(
        #"{"active":true,"run_id":"A","receiver_health":{"old":true},"receiver_summaries":{"same":{"type":"external_scanner_status"}}}"#
      )
    ) { _, _, _ in
      XCTFail("Direct snapshot cannot read history")
      throw NSError(domain: "unexpected", code: 1)
    }
    do {
      try await snapshot.refresh(capture: value(#"{"active":true,"run_id":"B"}"#)) { _, _, _ in
        throw NSError(domain: "fixture read failure", code: 1)
      }
      XCTFail("Expected fixture failure")
    } catch {
      XCTAssertNil(snapshot.health)
      XCTAssertTrue(snapshot.sourceEvents.isEmpty)
      XCTAssertFalse(snapshot.catchingUp)
    }
  }
  func testLegacyFallbackIsBoundedAndDoesNotMixRunOrSnapshotGeneration() async throws {
    var snapshot = ReceiverHealthSnapshot()
    let first = try page(
      #"{"records":[{"cursor":1,"source_id":"same","kind":"external_scanner_status","received_at_us":1,"payload":{"type":"external_scanner_status","host_dropped_observations":7}}],"next_after":1,"has_more":true}"#
    )
    var requests: [String] = []
    try await snapshot.refresh(capture: value(#"{"active":true,"run_id":"A"}"#)) {
      id, after, limit in
      requests.append(id)
      XCTAssertEqual(after, 0)
      XCTAssertEqual(limit, 500)
      return first
    }
    XCTAssertTrue(snapshot.catchingUp)
    try await snapshot.refresh(
      capture: value(#"{"active":true,"run_id":"B","receiver_summaries":{}}"#)
    ) { _, _, _ in
      XCTFail("Supported empty snapshot is authoritative")
      return first
    }
    XCTAssertTrue(snapshot.sourceEvents.isEmpty)
    let empty = try page(#"{"records":[],"next_after":0,"has_more":false}"#)
    try await snapshot.refresh(
      capture: value(#"{"active":false,"last":{"run_id":"C","state":"failed"}}"#)
    ) { id, after, limit in
      requests.append(id)
      XCTAssertEqual(after, 0)
      XCTAssertEqual(limit, 500)
      return empty
    }
    XCTAssertEqual(requests, ["A", "C"])
    XCTAssertTrue(snapshot.sourceEvents.isEmpty)
    XCTAssertFalse(snapshot.catchingUp)
  }
}
