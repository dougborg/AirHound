import XCTest
@testable import AirHoundCore

final class ReceiverFailureTests: XCTestCase {
  func testStableFailureCodesExplainRecoveryWithoutGuessingFromErrorText() throws {
    for (code, hint) in [
      ("receiver_helper_incompatible", "saved setup"),
      ("serial_no_valid_records", "does not establish whether UART bytes arrived"),
      ("serial_transport_failed", "another application"),
      ("external_receiver_failed", "retained diagnostics"),
      ("receiver_task_failed", "stopped unexpectedly"),
    ] {
      let data = Data("""
        {"receiver_health":{"receivers":[{"id":"fixture","scanners":{
        "wifi":{"state":"unavailable","reason":"\(code)"},
        "ble":{"state":"unavailable","reason":"\(code)"}}}]}}
        """.utf8)
      let value = try JSONDecoder().decode(JSONValue.self, from: data)
      let status = try XCTUnwrap(ReceiverStatus.decode(value, sourceEvents: [:]).first)
      XCTAssertTrue(status.detail.contains(hint))
      XCTAssertEqual(status.detail.components(separatedBy: hint).count, 2)
      XCTAssertEqual(status.hostDrops, "Not reported")
    }
  }
}
