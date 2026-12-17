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
}
