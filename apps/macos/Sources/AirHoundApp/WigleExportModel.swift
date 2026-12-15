import AirHoundCore
import Foundation
import SwiftUI

/// Separate from capture's busy/queued actions: a long export must never prevent Finish.
@MainActor
final class WigleExportModel: ObservableObject {
  @Published private(set) var running = false
  @Published private(set) var status = ""
  @Published private(set) var details = ""
  private var task: Task<Void, Never>?

  func start(
    run: StoredRun, destination: URL,
    operation: @escaping (String, URL) async throws -> WigleExportReport
  ) {
    guard !running else { return }
    guard run.canExportWigle else {
      status = "Finish this live recording before exporting."
      return
    }
    do { try WigleExport.validateNewDestination(destination) } catch {
      status = error.localizedDescription
      return
    }
    running = true
    status = "Exporting saved recording… Large recordings can take time."
    details = ""
    let runID = run.id
    task = Task {
      defer {
        running = false
        task = nil
      }
      do {
        let report = try await operation(runID, destination)
        // Completion may race Cancel after the backend publishes the CSV.
        status = "Saved local CSV to \(destination.path). \(report.summary)"
        details =
          report.skipSummary.isEmpty
          ? "No skipped records." : "Skipped records:\n\(report.skipSummary)"
        if report.exportedWifi == 0 && report.exportedBle == 0 {
          details += "\nNo eligible observations were exported. Review the skip reasons."
        }
      } catch {
        status = "Export did not report completion: \(error.localizedDescription)"
        details =
          "Check the destination before retrying with a new filename. Cancellation or forced termination can leave a private .partial file; no upload was attempted."
      }
    }
  }
  func cancel() { task?.cancel() }
}

struct WigleExportStatus: View {
  @ObservedObject var model: WigleExportModel
  var body: some View {
    if !model.status.isEmpty {
      VStack(alignment: .leading, spacing: 6) {
        HStack {
          if model.running { ProgressView().controlSize(.small) }
          Text(model.status).textSelection(.enabled)
          if model.running { Button("Cancel Export") { model.cancel() } }
        }
        if !model.details.isEmpty {
          Text(model.details).font(.caption).textSelection(.enabled)
        }
      }
    }
  }
}

struct WigleExportButton: View {
  let run: StoredRun
  @ObservedObject var model: WigleExportModel
  let connected: Bool
  let action: () -> Void
  var body: some View {
    Button("Export WiGLE CSV…", action: action)
      .disabled(!connected || model.running || !run.canExportWigle)
      .help("Export this finished or failed recording to a new local CSV. Nothing is uploaded.")
  }
}
