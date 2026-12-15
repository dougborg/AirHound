import Foundation
import XCTest

@testable import AirHoundCore

final class EstimatedSignalTests: XCTestCase {
  private var fixture: [String: Any] {
    [
      "type": "external_wifi_observation", "source": "mt7610u-lab", "schema_version": 1,
      "rssi_dbm": NSNull(), "rssi_validated": false, "full_calibration": false,
      "rssi_estimate_basis": "mt76_eeprom_formula", "estimated_rssi_dbm": -42,
    ]
  }
  private func decode(_ object: [String: Any]) throws -> Observation {
    try XCTUnwrap(
      Recording.decode(JSONSerialization.data(withJSONObject: object)).observations.first)
  }
  func testEstimateIsExplicitWithFixedProvenanceAndNeverMeasured() throws {
    let row = try decode(fixture)
    XCTAssertEqual(row.signal, "Estimated -42")
    XCTAssertTrue(row.signalDescription.contains("Estimated -42 dBm"))
    XCTAssertTrue(row.signalDescription.contains("MT7610U mt76 EEPROM formula"))
    XCTAssertTrue(row.signalDescription.contains("unvalidated, without full calibration"))
    XCTAssertNil(row.rssi)
    XCTAssertEqual(row.signalSort, Int.min)
    let raw = try XCTUnwrap(
      JSONSerialization.jsonObject(with: Data(row.raw.utf8)) as? [String: Any])
    XCTAssertTrue(raw["rssi_dbm"] is NSNull)
    XCTAssertEqual(raw["estimated_rssi_dbm"] as? Int, -42)
  }
  func testUnknownOrMalformedProvenanceCannotBecomeEstimate() throws {
    let changes: [(String, Any)] = [
      ("source", "other"), ("schema_version", 2), ("schema_version", true),
      ("rssi_estimate_basis", "claimed calibrated"), ("rssi_dbm", -50),
      ("rssi_validated", 0), ("rssi_validated", "false"), ("full_calibration", 0),
      ("full_calibration", true), ("estimated_rssi_dbm", true),
      ("estimated_rssi_dbm", "-42"), ("estimated_rssi_dbm", -42.5),
      ("estimated_rssi_dbm", -129), ("estimated_rssi_dbm", 128),
      ("estimated_rssi_dbm", NSNull()), ("estimated_rssi_dbm", [1]),
    ]
    for (key, value) in changes {
      var object = fixture
      object[key] = value
      let row = try decode(object)
      XCTAssertNil(row.estimatedRSSI, key)
      XCTAssertEqual(row.signal, "Unknown", key)
    }
    for key in fixture.keys where key != "type" {
      var object = fixture
      object.removeValue(forKey: key)
      XCTAssertNil(try decode(object).estimatedRSSI, key)
    }
  }
  func testMeasuredAndOtherMediaRemainUnchangedAndSortNumerically() throws {
    var external = fixture
    external["rssi_validated"] = true
    external["rssi_dbm"] = -55
    let measured = try decode(external)
    XCTAssertEqual(measured.signal, "-55")
    XCTAssertEqual(measured.signalDescription, "-55 dBm")
    XCTAssertEqual(measured.signalSort, -55)
    XCTAssertNil(measured.estimatedRSSI)
    for type in ["wifi_observation", "ble_observation", "wifi_packet_observation"] {
      var object = fixture
      object["type"] = type
      object["rssi"] = -60
      let row = try decode(object)
      XCTAssertEqual(row.signal, "-60")
      XCTAssertEqual(row.signalSort, -60)
      XCTAssertNil(row.estimatedRSSI)
    }
    let estimate = try decode(fixture)
    var missing = fixture
    missing["estimated_rssi_dbm"] = NSNull()
    XCTAssertEqual(estimate.signalSort, try decode(missing).signalSort)
    XCTAssertLessThan(estimate.signalSort, measured.signalSort)
  }
  func testProducerInt8BoundariesArePreservedAsEstimates() throws {
    for value in [-128, 0, 127] {
      var object = fixture
      object["estimated_rssi_dbm"] = value
      XCTAssertEqual(try decode(object).estimatedRSSI, value)
    }
  }
}
