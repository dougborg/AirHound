import XCTest

@testable import AirHoundCore

final class ExternalReceiverDiagnosticsTests: XCTestCase {
  private func decode(_ text: String) throws -> JSONValue {
    try JSONDecoder().decode(JSONValue.self, from: Data(text.utf8))
  }

  func testPrimaryFailureDoesNotImplyCleanupFailure() throws {
    // Sanitized subset of hostd/tests/fixtures/external-diagnostics-v1.json.
    let event = try decode(
      #"{"diagnostics_v1":{"last_failure":{"operation":"initialize","kind":"mcu_timeout","preparation_stage":"initialize_channel","mcu_command":12,"mcu_sequence":1},"last_cleanup_failure":null}}"#
    )
    let text = ExternalReceiverDiagnostics.describe(event)
    XCTAssertTrue(text.contains("Primary failure: initialize / mcu timeout"))
    XCTAssertTrue(text.contains("preparation: initialize channel"))
    XCTAssertTrue(text.contains("MCU command: 12"))
    XCTAssertTrue(text.contains("Cleanup failure: not reported."))
    XCTAssertTrue(text.contains("does not verify radio cleanup"))
  }

  func testPrimaryAndCleanupFailuresRemainSeparate() throws {
    let event = try decode(
      #"{"diagnostics_v1":{"last_failure":{"operation":"receive","kind":"mcu_timeout"},"last_cleanup_failure":{"operation":"recovery_shutdown","kind":"usb","usb_error":"no_device","retune_stage":"wait_dma_idle","register_poll":{"reason":"register_busy","register":520,"mask":8,"last_value":8},"drain_failure":"transfer_budget"}}}"#
    )
    let text = ExternalReceiverDiagnostics.describe(event)
    XCTAssertTrue(text.contains("Primary failure: receive / mcu timeout"))
    XCTAssertTrue(text.contains("Cleanup failure: recovery shutdown / usb"))
    XCTAssertTrue(text.contains("register poll: register busy"))
    XCTAssertTrue(text.contains("register: 520"))
    XCTAssertTrue(text.contains("drain: transfer budget"))
  }

  func testObservedInvalidReportDoesNotImplyLatestReportInvalid() throws {
    XCTAssertEqual(
      ExternalReceiverDiagnostics.describe(nil), "Receiver diagnostic details were not reported.")
    let invalid = try decode(#"{"diagnostics_invalid":true}"#)
    XCTAssertTrue(ExternalReceiverDiagnostics.describe(invalid).contains("invalid"))
    let retained = try decode(
      #"{"diagnostics_invalid":true,"diagnostics_v1":{"last_failure":{"operation":"receive","kind":"usb"},"last_cleanup_failure":null}}"#
    )
    let text = ExternalReceiverDiagnostics.describe(retained)
    XCTAssertTrue(text.hasPrefix("Retained receiver diagnostics (an invalid report was observed):"))
    XCTAssertTrue(text.contains("Primary failure: receive / usb"))
    XCTAssertFalse(text.contains("latest"))
    // The backend keeps diagnostics_invalid set even when a later valid report
    // replaces the retained details. The warning cannot date the invalid report.
    let laterValid = try decode(
      #"{"diagnostics_invalid":true,"diagnostics_v1":{"last_failure":{"operation":"stop_shutdown","kind":"other"},"last_cleanup_failure":null}}"#
    )
    let laterText = ExternalReceiverDiagnostics.describe(laterValid)
    XCTAssertTrue(laterText.contains("an invalid report was observed"))
    XCTAssertTrue(laterText.contains("Primary failure: stop shutdown / other"))
    XCTAssertFalse(laterText.contains("Primary failure: receive / usb"))
    XCTAssertFalse(laterText.contains("latest"))
  }

  func testUntrustedStringsAndOutOfRangeNumbersAreNotPresented() throws {
    let privateText = String(repeating: "PRIVATE", count: 10_000)
    let event: JSONValue = .object([
      "diagnostics_v1": .object([
        "last_failure": .object([
          "operation": .string(privateText), "kind": .string(privateText),
          "usb_error": .string(privateText), "preparation_stage": .string(privateText),
          "mcu_command": .integer(128), "mcu_sequence": .integer(-1),
          "register_poll": .object([
            "reason": .string("register_busy"), "register": .unsigned(UInt64.max),
          ]),
        ]), "last_cleanup_failure": .null,
      ])
    ])
    let text = ExternalReceiverDiagnostics.describe(event)
    XCTAssertFalse(text.contains("PRIVATE"))
    XCTAssertFalse(text.contains("MCU command"))
    XCTAssertFalse(text.contains("MCU sequence"))
    XCTAssertFalse(text.contains(String(UInt64.max)))
    XCTAssertLessThan(text.utf8.count, 1024)
  }

  func testReceiverMappingDoesNotBorrowAnotherSourcesDiagnostics() throws {
    let capture = try decode(
      #"{"receiver_health":{"receivers":[{"id":"selected","receiver":{"backend":"mt7610u_companion"},"scanners":{"wifi":{"state":"unavailable","reason":"external_receiver_failed"}}},{"id":"native","receiver":{"backend":"corebluetooth"},"scanners":{"ble":{"state":"unavailable","reason":"receiver_task_failed"}}}]}}"#
    )
    let foreign = try decode(
      #"{"type":"external_scanner_status","diagnostics_v1":{"last_failure":{"operation":"receive","kind":"usb"}}}"#
    )
    let rows = ReceiverStatus.decode(capture, sourceEvents: ["other": foreign])
    XCTAssertEqual(rows[0].retainedDiagnostics, "Receiver diagnostic details were not reported.")
    XCTAssertNil(rows[1].retainedDiagnostics)
    let matching = ReceiverStatus.decode(capture, sourceEvents: ["selected": foreign])
    XCTAssertTrue(
      try XCTUnwrap(matching[0].retainedDiagnostics).contains("Primary failure: receive / usb"))
  }
}
