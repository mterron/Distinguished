import Foundation

@MainActor final class ConnectionProfiles: ObservableObject {
  @Published private(set) var all: [SavedConnection] = []
  @Published private(set) var loadError: String?

  init() { reload() }

  func reload() {
    do {
      all = try ProfileStorage.load()
      loadError = nil
    } catch { loadError = "Could not load saved connections: \(error.localizedDescription)" }
  }

  func profile(_ id: UUID?) -> SavedConnection? { all.first { $0.id == id } }

  @discardableResult
  func save(name: String, server: String, username: String, pageSize: Int) throws -> SavedConnection
  {
    var updated = all
    let id = updated.first { $0.name.caseInsensitiveCompare(name) == .orderedSame }?.id ?? UUID()
    let profile = SavedConnection(
      id: id, name: name, server: server, username: username, pageSize: pageSize)
    if let index = updated.firstIndex(where: { $0.id == id }) {
      updated[index] = profile
    } else {
      updated.append(profile)
    }
    try commit(updated)
    return profile
  }

  func remove(_ id: UUID) throws {
    try commit(all.filter { $0.id != id })
  }

  func updatePageSize(_ id: UUID, to size: Int) throws {
    guard let index = all.firstIndex(where: { $0.id == id }) else { return }
    var updated = all
    updated[index].pageSize = size
    try commit(updated)
  }

  private func commit(_ updated: [SavedConnection]) throws {
    if loadError != nil {
      throw BackendError(
        message:
          "Saved connections could not be loaded; not saving to avoid overwriting them")
    }
    try ProfileStorage.save(updated)
    all = updated
  }
}
