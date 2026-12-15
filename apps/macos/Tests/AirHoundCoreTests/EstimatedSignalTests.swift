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
    XCTAssertEqual(row.signal, "-42")
    XCTAssertTrue(row.signalDescription.contains("-42 dBm"))
    XCTAssertTrue(row.signalDescription.contains("MT7610U mt76 EEPROM formula"))
    XCTAssertEqual(row.signalValidation, "Not validated")
    XCTAssertEqual(row.signalCalibration, "Full calibration not performed")
    XCTAssertEqual(row.signalStrength, -42)
    XCTAssertNil(row.rssi)
    XCTAssertEqual(row.signalSort, -42)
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
    XCTAssertGreaterThan(estimate.signalSort, try decode(missing).signalSort)
    XCTAssertGreaterThan(estimate.signalSort, measured.signalSort)
    XCTAssertEqual(
      [estimate, measured, try decode(missing)].sorted { $0.signalSort < $1.signalSort }.map(
        \.signal), ["Unknown", "-55", "-42"])
    XCTAssertEqual(measured.signalValidation, "Validated")
  }
  func testNormalizedSignalKeepsProvenanceSeparateAndRejectsContradictions() throws {
    var object = fixture
    object["signal_strength_dbm"] = -42
    object["signal_strength_validation"] = "unvalidated"
    object["signal_strength_calibration"] = "not_fully_calibrated"
    object["signal_strength_basis"] = "mt76_eeprom_formula"
    let row = try decode(object)
    XCTAssertEqual(row.signalStrength, -42)
    XCTAssertEqual(row.signalQuality, "Estimated · unvalidated")
    XCTAssertNil(row.rssi)
    for (key, value) in [
      ("signal_strength_dbm", -41 as Any), ("signal_strength_validation", "validated"),
      ("signal_strength_calibration", "calibrated"), ("signal_strength_basis", "unknown"),
    ] {
      var bad = object
      bad[key] = value
      XCTAssertNil(try decode(bad).estimatedRSSI)
    }
    object.removeValue(forKey: "signal_strength_basis")
    XCTAssertNil(try decode(object).estimatedRSSI)
  }
  func testMalformedMeasuredExternalSignalIsNotNumeric() throws {
    var valid = fixture
    valid["rssi_validated"] = true
    valid["rssi_dbm"] = -55
    for (key, value) in [
      ("rssi_validated", 1 as Any), ("rssi_dbm", true), ("rssi_dbm", -55.5), ("rssi_dbm", 128),
      ("rssi_dbm", -129),
    ] {
      var bad = valid
      bad[key] = value
      let row = try decode(bad)
      XCTAssertNil(row.rssi)
      XCTAssertNil(row.signalStrength)
      XCTAssertEqual(row.signalSort, Int.min)
    }
  }
  func testAbsentCalibrationDoesNotBecomeValidated() throws {
    let row = try decode(["type": "wifi_observation", "rssi": -60])
    XCTAssertEqual(row.signalValidation, "Not reported")
    XCTAssertEqual(row.signalCalibration, "Not reported")
    XCTAssertEqual(row.signalQuality, "Reported RSSI")
  }
  func testProducerInt8BoundariesArePreservedAsEstimates() throws {
    for value in [-128, 0, 127] {
      var object = fixture
      object["estimated_rssi_dbm"] = value
      XCTAssertEqual(try decode(object).estimatedRSSI, value)
    }
  }
}
