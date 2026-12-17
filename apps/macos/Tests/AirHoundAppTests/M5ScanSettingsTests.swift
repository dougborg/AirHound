import AirHoundCore
import XCTest

@testable import AirHoundApp

@MainActor
final class M5ScanSettingsTests: XCTestCase {
  func testM5SelectionRoundTripsAndListenOnlyRemovesRequest() throws {
    let suite = "AirHound-M5-" + UUID().uuidString
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let session = SessionModel(preferences: defaults)
    let original =
      #"{"version":1,"future_option":true,"receivers":[{"id":"m5","source":{"kind":"airhound_serial","baud":460800,"port":"fixture","other":42}},{"id":"second","source":{"kind":"native_ble"}}]}"#
    session.configText = original
    XCTAssertEqual(M5ScanMode(session.plannedReceivers.first?.source["ble_scan"]), .listen)
    let choices: [(M5ScanMode, String)] = [
      (.automatic, #"{"mode":"automatic"}"#),
      (.fixed(37), #"{"mode":"fixed","channel":37}"#),
      (.fixed(38), #"{"mode":"fixed","channel":38}"#),
      (.fixed(39), #"{"mode":"fixed","channel":39}"#),
      (.rotating, #"{"mode":"rotating","channels":[37,38,39],"dwell_ms":1000}"#),
      (.coordinated, #"{"mode":"coordinated"}"#),
    ]
    for (mode, json) in choices {
      session.planSourceField(id: "m5", field: "ble_scan", value: mode.plan)
      let scan = session.plannedReceivers.first?.source["ble_scan"]
      XCTAssertEqual(scan, try JSONDecoder().decode(JSONValue.self, from: Data(json.utf8)))
      XCTAssertEqual(M5ScanMode(scan), mode)
    }
    session.planSourceField(id: "m5", field: "ble_scan", value: M5ScanMode.listen.plan)
    XCTAssertEqual(
      try JSONDecoder().decode(JSONValue.self, from: Data(session.configText.utf8)),
      try JSONDecoder().decode(JSONValue.self, from: Data(original.utf8)))
  }

  func testRotationPreservesPartialAndInvalidValuesForBackendValidation() throws {
    let suite = "AirHound-M5-" + UUID().uuidString
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let session = SessionModel(preferences: defaults)
    session.configText =
      #"{"version":1,"receivers":[{"id":"m5","source":{"kind":"airhound_serial","ble_scan":{"mode":"rotating","channels":[39,37],"dwell_ms":250}}}]}"#
    var scan: JSONValue? { session.plannedReceivers.first?.source["ble_scan"] }
    XCTAssertEqual(M5ScanMode.text(scan?["channels"], channels: true), "39, 37")
    session.setM5Rotation(id: "m5", field: "channels", text: "38,")
    session.setM5Rotation(id: "m5", field: "dwell_ms", text: "")
    XCTAssertEqual(scan?["channels"], .string("38,"))
    XCTAssertEqual(scan?["dwell_ms"], .string(""))
    session.setM5Rotation(id: "m5", field: "channels", text: "38, 37,38")
    session.setM5Rotation(id: "m5", field: "dwell_ms", text: "60001")
    XCTAssertEqual(scan?["channels"], .array([.integer(38), .integer(37), .integer(38)]))
    XCTAssertEqual(scan?["dwell_ms"], .integer(60001))
    session.busy = true
    session.setM5Rotation(id: "m5", field: "dwell_ms", text: "250")
    XCTAssertEqual(scan?["dwell_ms"], .integer(60001))
  }

  func testUnsupportedImportsAreNeverPresentedAsDefaults() throws {
    let suite = "AirHound-M5-" + UUID().uuidString
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let session = SessionModel(preferences: defaults)
    for json in [
      #"{"mode":"fixed","channel":40}"#, #"{"mode":"future"}"#,
      #"{"mode":"automatic","future":true}"#,
      #"{"mode":"rotating","channels":[37,"bad"],"dwell_ms":250}"#,
    ] {
      let value = try JSONDecoder().decode(JSONValue.self, from: Data(json.utf8))
      session.configText =
        #"{"version":1,"receivers":[{"id":"m5","source":{"kind":"airhound_serial","ble_scan":\#(json)}}]}"#
      XCTAssertEqual(M5ScanMode(session.plannedReceivers.first?.source["ble_scan"]), .custom)
      session.setM5Rotation(id: "m5", field: "dwell_ms", text: "1000")
      session.planSourceField(id: "m5", field: "baud", value: .integer(460800))
      XCTAssertEqual(session.plannedReceivers.first?.source["ble_scan"], value)
    }
  }

  func testLegacyAndExplicitModeSupportPreserveImports() throws {
    let session = SessionModel()
    session.connected = true
    session.captureEnabled = true
    session.configText =
      #"{"version":1,"receivers":[{"id":"m5","source":{"kind":"airhound_serial","baud":460800,"port":"fixture","ble_scan":{"mode":"rotating","channels":[39,37],"dwell_ms":250}}}]}"#
    session.m5ScanModes = SessionModel.advertisedM5Modes(.object([:]))
    XCTAssertNil(session.m5ScanModes)
    XCTAssertTrue(session.supportsM5(.rotating))
    XCTAssertNil(session.startUnavailableReason)
    let original = session.configText
    session.m5ScanModes = SessionModel.advertisedM5Modes(
      .object([
        "airhound_serial_ble_scan_modes": .array([.string("fixed")])
      ]))
    XCTAssertNotNil(session.startUnavailableReason)
    XCTAssertFalse(session.supportsM5(.rotating))
    session.setM5Mode(id: "m5", mode: .automatic)
    session.setM5Rotation(id: "m5", field: "dwell_ms", text: "1000")
    XCTAssertEqual(session.configText, original)
    session.setM5Mode(id: "m5", mode: .fixed(38))
    XCTAssertNil(session.startUnavailableReason)
    XCTAssertEqual(session.plannedReceivers.first?.source["ble_scan"], M5ScanMode.fixed(38).plan)
    session.m5ScanModes = SessionModel.advertisedM5Modes(
      .object([
        "airhound_serial_ble_scan_modes": .array([])
      ]))
    XCTAssertNotNil(session.startUnavailableReason)
    session.setM5Mode(id: "m5", mode: .listen)
    XCTAssertNil(session.startUnavailableReason)
    XCTAssertNil(session.plannedReceivers.first?.source["ble_scan"])
    session.disconnect()
    XCTAssertNil(session.m5ScanModes)
  }

  func testCoordinatedIdentityRequiresExactStartAndResolution() throws {
    let session = SessionModel()
    session.connected = true
    let request =
      #"{"version":1,"receivers":[{"id":"m5","source":{"kind":"airhound_serial","baud":460800,"port":"fixture","ble_scan":{"mode":"coordinated"}}}]}"#
    let receipt = try JSONDecoder().decode(
      JSONValue.self,
      from: Data(
        #"{"active":true,"run_id":"run-1","receiver_health":{"receivers":[{"id":"m5","receiver":{"adapter_info":"actual"}}]}}"#
          .utf8))
    func stored(_ plan: String, id: String = "run-1") throws -> StoredRun {
      try JSONDecoder().decode(
        StoredRun.self,
        from: Data(
          #"{"id":"\#(id)","state":"recording","mode":"live","started_at_us":0,"record_count":0,"config":{"session":\#(plan)}}"#
            .utf8))
    }
    for assignment in [
      #"{"mode":"fixed","channel":38}"#, #"{"mode":"rotating","channels":[37,39],"dwell_ms":1000}"#,
    ] {
      let plan = request.replacingOccurrences(of: #"{"mode":"coordinated"}"#, with: assignment)
      let run = try stored(plan)
      session.configText = request
      session.runs = [run]
      session.recordStart(receipt, request: Data(request.utf8), resolved: nil)
      XCTAssertNil(session.currentReceiverIdentity(id: "m5"))
      session.recordStart(receipt, request: Data(request.utf8), resolved: run.config["session"])
      XCTAssertEqual(session.currentReceiverIdentity(id: "m5")?["adapter_info"], .string("actual"))
      session.runs = [
        try stored(
          plan.replacingOccurrences(of: assignment, with: #"{"mode":"fixed","channel":37}"#))
      ]
      XCTAssertNil(session.currentReceiverIdentity(id: "m5"))
      session.runs = [run]
      session.configText = request + " "
      XCTAssertNil(session.currentReceiverIdentity(id: "m5"))
      session.configText = request
      session.runs = [try stored(plan, id: "other")]
      guard case .object(var other) = receipt else { return XCTFail() }
      other["run_id"] = .string("other")
      session.capture = .object(other)
      XCTAssertNil(session.currentReceiverIdentity(id: "m5"))
      session.capture = receipt
      let changed = try stored(plan.replacingOccurrences(of: "fixture", with: "other"))
      session.runs = [changed]
      XCTAssertNil(session.currentReceiverIdentity(id: "m5"))
      session.recordStart(receipt, request: Data(request.utf8), resolved: changed.config["session"])
      XCTAssertNil(session.currentReceiverIdentity(id: "m5"))
    }
  }
}
