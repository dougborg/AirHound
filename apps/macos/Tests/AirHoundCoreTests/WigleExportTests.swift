import Foundation
import XCTest

@testable import AirHoundCore

final class WigleExportTests: XCTestCase {
  func testReportIncludesSortedSkipsAndZeroRows() throws {
    let data = Data(
      #"{"records_examined":3,"exported_wifi":0,"exported_ble":0,"skipped":{"missing_location":2,"invalid_address":1}}"#
        .utf8)
    let report = try JSONDecoder().decode(WigleExportReport.self, from: data)
    XCTAssertEqual(report.recordsExamined, 3)
    XCTAssertEqual(report.exportedEstimatedWifi, 0)
    XCTAssertEqual(report.skipSummary, "invalid_address: 1\nmissing_location: 2")
    XCTAssertTrue(report.summary.contains("0 Wi-Fi and 0 Bluetooth"))
    for invalid in [
      #"{"records_examined":-1,"exported_wifi":0,"exported_ble":0,"skipped":{}}"#,
      #"{"records_examined":true,"exported_wifi":0,"exported_ble":0,"skipped":{}}"#,
      #"{"records_examined":1,"exported_wifi":0,"exported_ble":0,"skipped":{"bad":-1}}"#,
    ] {
      XCTAssertThrowsError(
        try JSONDecoder().decode(WigleExportReport.self, from: Data(invalid.utf8)))
    }
  }
  func testEstimateCountIsReportedAndMalformedCountsRejected() throws {
    func report(_ value: String) throws -> WigleExportReport {
      try JSONDecoder().decode(
        WigleExportReport.self,
        from: Data(
          "{\"records_examined\":3,\"exported_wifi\":2,\"exported_ble\":1,\"exported_estimated_wifi\":\(value),\"skipped\":{}}"
            .utf8))
    }
    let value = try report("2")
    XCTAssertEqual(value.exportedEstimatedWifi, 2)
    XCTAssertTrue(value.summary.contains("2 Wi-Fi rows use estimated signal strength"))
    for invalid in ["-1", "true", "3", "1.5", "\"2\""] { XCTAssertThrowsError(try report(invalid)) }
  }
  func testExistingFileAndDanglingSymlinkAreNeverAccepted() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: root) }
    let fresh = root.appendingPathComponent("fresh.csv")
    XCTAssertNoThrow(try WigleExport.validateNewDestination(fresh))
    let original = Data("preserve".utf8)
    try original.write(to: fresh)
    XCTAssertThrowsError(try WigleExport.validateNewDestination(fresh))
    let link = root.appendingPathComponent("dangling.csv")
    try FileManager.default.createSymbolicLink(
      at: link, withDestinationURL: root.appendingPathComponent("missing"))
    XCTAssertThrowsError(try WigleExport.validateNewDestination(link))
    XCTAssertEqual(try Data(contentsOf: fresh), original)
    XCTAssertThrowsError(
      try WigleExport.validateNewDestination(URL(string: "https://example.test/a.csv")!))
  }
  func testClientUsesOnlySelectedRunLocalExportCommand() async throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: root) }
    let script = root.appendingPathComponent("backend-fixture")
    let source = """
      #!/bin/sh
      [ "$#" = 8 ] && [ "$1" = client ] && [ "$2" = --socket ] && [ "$3" = /fixture.sock ] && [ "$4" = export-wigle ] && [ "$5" = --run-id ] && [ "$6" = selected-run ] && [ "$7" = --output ] || exit 9
      printf '%s' '{"records_examined":0,"exported_wifi":0,"exported_ble":0,"skipped":{}}'
      """
    try Data(source.utf8).write(to: script)
    try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: script.path)
    let client = BackendClient(
      executable: script, socket: URL(fileURLWithPath: "/fixture.sock"),
      process: DiscoveryProcess(scheduling: ProcessScheduling(now: { 0 })))
    let report = try await client.exportWigle(
      runID: "selected-run", to: root.appendingPathComponent("new.csv"))
    XCTAssertEqual(report.recordsExamined, 0)
  }

  func testOnlyTerminalLiveRunsAreEligible() throws {
    for mode in ["live", "replay", "import"] {
      for state in ["running", "paused", "finished", "failed"] {
        for ended in ["null", "2"] {
          let data = Data(
            "{\"id\":\"run\",\"state\":\"\(state)\",\"mode\":\"\(mode)\",\"started_at_us\":1,\"ended_at_us\":\(ended),\"record_count\":0,\"config\":{}}"
              .utf8)
          let run = try JSONDecoder().decode(StoredRun.self, from: data)
          XCTAssertEqual(
            run.canExportWigle,
            mode == "live" && ["finished", "failed"].contains(state) && ended != "null")
        }
      }
    }
    XCTAssertTrue(WigleExport.privacyNotice.contains("precise receiver locations"))
    XCTAssertTrue(WigleExport.privacyNotice.contains("Nothing is uploaded"))
  }
}
