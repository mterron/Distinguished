import Foundation

struct ConnectionSettings {
  var server = ""
  var username = ""
  var password = ""
  var pageSize = DirectoryModel.defaultPageSize
}

struct SearchSettings {
  var base = ""
  var filter = "(objectClass=*)"
  var scope: LDAPClient.Scope = .subtree
  var limit = 0
}

private struct SessionSnapshot {
  var settings: ConnectionSettings
  var profileID: UUID?
}

@MainActor final class DirectoryModel: ObservableObject {
  nonisolated static let allowedPageSizes = [50, 100, 200, 500, 1000]
  nonisolated static let defaultPageSize = 200

  let profiles: ConnectionProfiles

  @Published var settings = ConnectionSettings()
  @Published private(set) var activeProfileID: UUID?
  @Published private(set) var connected = false
  @Published private(set) var busy = false
  @Published private(set) var status = "Choose a connection."
  @Published var tlsWarning = false
  @Published private(set) var sessionID = 0
  private var tlsExceptionIdentity: (server: String, username: String)?

  @Published var connectionSheet = false
  @Published private(set) var choosingSavedConnection = false
  @Published var saveConnectionSheet = false
  @Published var savedConnectionName = ""
  @Published var inspectorVisible = true
  @Published var showBinaryAttributes = false
  @Published var attributeFilter = ""

  private(set) var roots: [DirectoryNode] = [] { didSet { treeObserver?(.reset) } }
  var treeObserver: ((TreeChange) -> Void)?
  @Published private(set) var domainLabel: String?
  @Published private(set) var selected: Entry?
  @Published private(set) var detailLoading = false
  private var details: [String: Entry] = [:]
  private var detailTask: Task<Void, Never>?
  private var sessionClient: LDAPClient?
  private var sessionSnapshot: SessionSnapshot?
  @Published private(set) var rootDSE: Entry?
  @Published private(set) var rootDSELoading = false
  @Published private(set) var rootDSEError: String?
  @Published private(set) var attributeSchema: [String: AttributeSyntax] = [:]
  @Published private(set) var schemaStatus: String?

  @Published var search = SearchSettings()
  @Published private(set) var searchResults: [Entry] = []
  @Published var searchSelectionID: String?
  @Published private(set) var searching = false
  var searchSelected: Entry? { searchResults.first { $0.id == searchSelectionID } }

  init() {
    profiles = ConnectionProfiles()
    if let error = profiles.loadError { status = error }
  }

  private var client: LDAPClient {
    LDAPClient(server: settings.server, username: settings.username, password: settings.password)
  }

  var dividerKey: String {
    guard connected, let snapshot = sessionSnapshot else { return "" }
    return snapshot.profileID?.uuidString
      ?? "\(snapshot.settings.server.lowercased())|\(snapshot.settings.username.lowercased())"
  }

  func showConnectionPicker() {
    settings.password = ""
    choosingSavedConnection = true
    connectionSheet = true
  }

  func choose(_ profile: SavedConnection) {
    guard !busy else { return }
    let size =
      profile.pageSize.flatMap { Self.allowedPageSizes.contains($0) ? $0 : nil }
      ?? Self.defaultPageSize
    settings = ConnectionSettings(
      server: profile.server, username: profile.username, password: "", pageSize: size)
    activeProfileID = profile.id
    savedConnectionName = profile.name
    choosingSavedConnection = false
    connectionSheet = true
    status = "Enter the password for \(profile.name) to connect."
  }

  func newConnection() {
    activeProfileID = nil
    settings = ConnectionSettings()
    choosingSavedConnection = false
    connectionSheet = true
  }

  func removeProfile(_ profile: SavedConnection) {
    do {
      try profiles.remove(profile.id)
      if activeProfileID == profile.id { activeProfileID = nil }
    } catch { status = "Could not remove connection: \(error.localizedDescription)" }
  }

  func prepareSaveConnection() {
    guard connected else { return }
    savedConnectionName =
      profiles.profile(activeProfileID)?.name
      ?? profiles.all.first { $0.server == settings.server && $0.username == settings.username }?
      .name
      ?? settings.server
    saveConnectionSheet = true
  }

  func saveCurrentConnection() {
    guard connected else { return }
    let name = savedConnectionName.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !name.isEmpty else { return }
    do {
      let profile = try profiles.save(
        name: name, server: settings.server, username: settings.username,
        pageSize: settings.pageSize)
      activeProfileID = profile.id
      sessionSnapshot?.profileID = profile.id
      saveConnectionSheet = false
      status = "Saved connection \(name)."
    } catch { status = "Could not save connection: \(error.localizedDescription)" }
  }

  func setPageSize(_ size: Int) {
    guard Self.allowedPageSizes.contains(size), settings.pageSize != size else { return }
    let previous = settings.pageSize
    settings.pageSize = size
    sessionSnapshot?.settings.pageSize = size
    guard let profile = profiles.profile(activeProfileID),
      profile.server == settings.server, profile.username == settings.username
    else { return }
    do { try profiles.updatePageSize(profile.id, to: size) } catch {
      settings.pageSize = previous
      sessionSnapshot?.settings.pageSize = previous
      status = "Could not save page size: \(error.localizedDescription)"
    }
  }

  func connect() {
    guard !busy else { return }
    if let identity = tlsExceptionIdentity,
      identity.server != settings.server || identity.username != settings.username
    {
      clearTLSException()
    }
    guard !settings.password.isEmpty else {
      status = "Enter a password to connect."
      connectionSheet = true
      return
    }
    endSession()
    busy = true
    status = "Connecting and reading RootDSE…"
    let client = self.client
    let attempt = SessionSnapshot(settings: settings, profileID: activeProfileID)
    let session = sessionID
    let pageSize = settings.pageSize
    client.disconnect()
    sessionClient = client
    Task {
      defer { if session == sessionID { busy = false } }
      let root: Entry
      do {
        guard
          let found = try await client.query(
            base: "", scope: .base, filter: "(objectClass=*)", pageSize: pageSize
          ).entries.first
        else {
          throw BackendError(message: "RootDSE returned no entry")
        }
        root = found
      } catch {
        guard session == sessionID else { return }
        status = error.localizedDescription
        if tlsExceptionIdentity == nil,
          error.localizedDescription.localizedCaseInsensitiveContains(
            "validity period in the certificate exceeds the maximum allowed")
        {
          tlsWarning = true
        }
        return
      }
      guard session == sessionID else { return }
      rootDSE = root
      connected = true
      sessionSnapshot = attempt
      connectionSheet = false
      loadSchema(client: client, session: session)
      guard let base = root.value("defaultNamingContext") ?? root.value("namingContexts"),
        !base.isEmpty
      else {
        selected = root
        status = "Connected. The server returned no naming context."
        return
      }
      search.base = base
      status = "Loading domain root…"
      do {
        guard
          let domain = try await client.query(
            base: base, scope: .base, filter: "(objectClass=*)", pageSize: pageSize
          ).entries.first
        else {
          throw BackendError(message: "Domain root returned no object")
        }
        guard session == sessionID else { return }
        details[domain.id] = domain
        domainLabel = domain.label
        roots = [DirectoryNode(domain)]
        selected = domain
        status = "Connected to \(base)."
      } catch {
        guard session == sessionID else { return }
        selected = root
        status = "RootDSE loaded. Domain root: \(error.localizedDescription)"
      }
    }
  }

  func disconnect() {
    clearTLSException()
    endSession()
    settings.password = ""
    status = "Disconnected"
  }

  func cancelConnectionSheet() {
    connectionSheet = false
    choosingSavedConnection = false
    if connected, let snapshot = sessionSnapshot {
      settings = snapshot.settings
      activeProfileID = snapshot.profileID
    } else {
      settings.password = ""
      status = "Not connected"
    }
  }

  func cancelSaveConnection() {
    saveConnectionSheet = false
  }

  func approveTLSException() {
    tlsWarning = false
    client.setTLSException(true)
    tlsExceptionIdentity = (settings.server, settings.username)
    connect()
  }

  private func clearTLSException() {
    if let identity = tlsExceptionIdentity {
      LDAPClient(server: identity.server, username: identity.username, password: "")
        .setTLSException(false)
    }
    tlsExceptionIdentity = nil
    tlsWarning = false
  }

  private func endSession() {
    closePages(roots)
    sessionClient?.disconnect()
    sessionClient = nil
    sessionSnapshot = nil
    sessionID += 1
    roots = []
    detailTask?.cancel()
    detailTask = nil
    details = [:]
    detailLoading = false
    selected = nil
    domainLabel = nil
    rootDSE = nil
    rootDSEError = nil
    rootDSELoading = false
    attributeSchema = [:]
    schemaStatus = nil
    searchResults = []
    searchSelectionID = nil
    searching = false
    busy = false
    connected = false
  }

  private func closePages(_ nodes: [DirectoryNode]) {
    for node in nodes {
      LDAPClient.closePage(node.pageSession)
      closePages(node.children)
    }
  }

  private func loadSchema(client: LDAPClient, session: Int) {
    Task {
      do {
        let definitions = try await client.loadSchema()
        guard session == sessionID else { return }
        attributeSchema = definitions
        schemaStatus = "Loaded \(definitions.count) attribute definitions."
      } catch {
        guard session == sessionID else { return }
        schemaStatus = "Schema unavailable: \(error.localizedDescription)"
      }
    }
  }

  func refreshRootDSE() {
    guard connected, !rootDSELoading, let client = sessionClient else { return }
    rootDSELoading = true
    rootDSEError = nil
    let session = sessionID
    let pageSize = settings.pageSize
    Task {
      defer { if session == sessionID { rootDSELoading = false } }
      do {
        let entries = try await client.query(
          base: "", scope: .base, filter: "(objectClass=*)", pageSize: pageSize
        ).entries
        guard session == sessionID else { return }
        if let root = entries.first {
          rootDSE = root
        } else {
          rootDSEError = "RootDSE returned no entry."
        }
      } catch {
        guard session == sessionID else { return }
        rootDSEError = error.localizedDescription
      }
    }
  }

  func select(_ entry: Entry) {
    detailTask?.cancel()
    if let cached = details[entry.id] {
      selected = cached
      detailLoading = false
      return
    }
    selected = entry
    guard connected, entry.kind != .referral, !entry.dn.isEmpty, let client = sessionClient
    else {
      detailLoading = false
      return
    }
    detailLoading = true
    let session = sessionID
    let id = entry.id
    detailTask = Task {
      try? await Task.sleep(for: .milliseconds(150))
      guard !Task.isCancelled else { return }
      do {
        let full = try await client.readEntry(dn: entry.dn)
        guard session == sessionID else { return }
        details[id] = full
        if selected?.id == id {
          selected = full
          detailLoading = false
        }
      } catch {
        guard session == sessionID, selected?.id == id else { return }
        detailLoading = false
        status = "Unable to read \(entry.label): \(error.localizedDescription)"
      }
    }
  }

  func collapse(_ node: DirectoryNode) {
    if releasePages(node) { treeObserver?(.reloaded(node)) }
  }

  private func releasePages(_ node: DirectoryNode) -> Bool {
    var released = false
    for child in node.children {
      if releasePages(child) { released = true }
    }
    if node.pageSession != 0 || node.loading {
      LDAPClient.closePage(node.pageSession)
      node.reset()
      released = true
    }
    return released
  }

  func expand(_ node: DirectoryNode) {
    guard node.entry.isContainer, !node.loaded else { return }
    loadPage(node, first: true)
  }

  func loadMore(_ node: DirectoryNode) { loadPage(node, first: false) }

  func retryPage(_ node: DirectoryNode) {
    update(node) { node.pagingFailed = false }
    loadPage(node, first: !node.loaded || node.pageSession == 0)
  }

  private func loadPage(_ node: DirectoryNode, first: Bool) {
    guard connected, !node.loading, let client = sessionClient else { return }
    if !first && (!node.hasMore || node.pageSession == 0 || node.pagingFailed) { return }
    let session = sessionID
    let pageSize = settings.pageSize
    let token = node.pageSession
    let generation = node.generation
    update(node) { node.loading = true }
    Task {
      let result: Result<LDAPClient.Page, Error>
      do {
        if first {
          result = .success(try await client.startPage(base: node.entry.dn, pageSize: pageSize))
        } else {
          result = .success(try await LDAPClient.nextPage(token))
        }
      } catch { result = .failure(error) }
      guard session == sessionID, generation == node.generation else {
        if case .success(let page) = result { LDAPClient.closePage(page.session) }
        return
      }
      update(node) {
        node.loading = false
        switch result {
        case .success(let page):
          _ = node.append(page.entries)
          node.loaded = true
          node.pagingFailed = false
          node.pageSession = page.session
          node.hasMore = page.hasMore
          node.truncated = page.truncated
          status =
            "Loaded \(node.children.count) objects under \(node.entry.label)"
            + (page.hasMore
              ? " (more available)" : page.truncated ? " (server size limit reached)" : "")
        case .failure(let error):
          node.pagingFailed = true
          node.pageSession = 0
          status = "Unable to load \(node.entry.label): \(error.localizedDescription)"
        }
      }
    }
  }

  private func update(_ node: DirectoryNode, _ body: () -> Void) {
    let wasShown = node.showsPagingRow
    let before = node.children.count
    body()
    treeObserver?(
      .changed(node, inserted: before..<node.children.count, pagingRowWasShown: wasShown))
  }

  func runSearch() {
    guard connected, !searching, let client = sessionClient else { return }
    searching = true
    status = "Searching…"
    let session = sessionID
    let request = search
    let pageSize = settings.pageSize
    Task {
      defer { if session == sessionID { searching = false } }
      do {
        let result = try await client.query(
          base: request.base, scope: request.scope, filter: request.filter,
          pageSize: pageSize, maximum: request.limit)
        guard session == sessionID else { return }
        searchResults = result.entries
        searchSelectionID = result.entries.first?.id
        status =
          "\(result.entries.count) search results"
          + (result.truncated ? ", truncated by the server's size limit." : ".")
      } catch {
        guard session == sessionID else { return }
        status = error.localizedDescription
      }
    }
  }
}
