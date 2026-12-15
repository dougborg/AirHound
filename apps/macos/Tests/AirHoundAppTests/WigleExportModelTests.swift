import AirHoundCore
import AirHoundTestSupport
import XCTest

@testable import AirHoundApp

@MainActor
final class WigleExportModelTests: XCTestCase {
  private func run(_ id: String = "selected-run") throws -> StoredRun {
    try JSONDecoder().decode(
      StoredRun.self,
      from: Data(
        "{\"id\":\"\(id)\",\"state\":\"failed\",\"mode\":\"live\",\"started_at_us\":1,\"ended_at_us\":2,\"record_count\":3,\"config\":{}}"
          .utf8))
  }
  func testSingleCapturedRunAndCompleteSkipSummary() async throws {
    let model = WigleExportModel()
    let path = FileManager.default.temporaryDirectory.appendingPathComponent(
      UUID().uuidString + ".csv")
    let (started, notify) = AsyncStream<Void>.makeStream()
    var iterator = started.makeAsyncIterator()
    var continuation: CheckedContinuation<WigleExportReport, Error>?
    let report = try JSONDecoder().decode(
      WigleExportReport.self,
      from: Data(
        #"{"records_examined":3,"exported_wifi":0,"exported_ble":0,"skipped":{"missing_location":3}}"#
          .utf8))
    var ids: [String] = []
    model.start(run: try run(), destination: path) { id, url in
      ids.append(id)
      XCTAssertEqual(url, path)
      return try await withCheckedThrowingContinuation {
        continuation = $0
        notify.yield(())
      }
    }
    model.start(run: try run("wrong-run"), destination: path) { _, _ in
      XCTFail("Duplicate export")
      return report
    }
    _ = await iterator.next()
    XCTAssertTrue(model.running)
    continuation?.resume(returning: report)
    try await awaitModelState([model.objectWillChange]) { !model.running }
    XCTAssertEqual(ids, ["selected-run"])
    XCTAssertTrue(model.status.contains("Saved local CSV"))
    XCTAssertTrue(model.details.contains("missing_location: 3"))
    XCTAssertTrue(model.details.contains("No eligible observations"))
  }
  func testCancellationDoesNotClaimDeletedOrCompletedOutput() async throws {
    let model = WigleExportModel()
    let path = FileManager.default.temporaryDirectory.appendingPathComponent(
      UUID().uuidString + ".csv")
    let (started, notify) = AsyncStream<Void>.makeStream()
    var iterator = started.makeAsyncIterator()
    var continuation: CheckedContinuation<WigleExportReport, Error>?
    model.start(run: try run(), destination: path) { _, _ in
      try await withCheckedThrowingContinuation {
        continuation = $0
        notify.yield(())
      }
    }
    _ = await iterator.next()
    model.cancel()
    continuation?.resume(throwing: CancellationError())
    try await awaitModelState([model.objectWillChange]) { !model.running }
    XCTAssertTrue(model.status.contains("did not report completion"))
    XCTAssertTrue(model.details.contains(".partial"))
    XCTAssertFalse(model.status.contains("Saved local CSV"))
  }
}
