import AppKit
import SwiftUI

struct PageSizeMenu: View {
    @ObservedObject var model: DirectoryModel

    var body: some View {
        Menu {
            Picker("Objects per page", selection: Binding(get: { model.settings.pageSize }, set: { model.setPageSize($0) })) {
                ForEach(DirectoryModel.allowedPageSizes, id: \.self) { size in
                    Text("\(size) objects").tag(size)
                }
            }
            .pickerStyle(.inline)
        } label: {
            Label("Objects per page", systemImage: "gearshape")
        }
        .labelStyle(.iconOnly)
        .menuStyle(.button)
        .fixedSize()
        .help("Objects fetched in each LDAP request: \(model.settings.pageSize)")
    }
}

struct ContentView: View {
    @ObservedObject var model: DirectoryModel
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow

    var body: some View {
        let open = openWindow
        let binaryAction = BinaryWindowAction { open(value: $0) }
        VStack(spacing: 0) {
            BrowserSplit(dividerKey: model.dividerKey, inspectorVisible: $model.inspectorVisible) {
                directoryPane
            } inspector: {
                AttributeInspector(model: model, entry: model.selected, loading: model.detailLoading)
                    .environment(\.binaryWindowAction, binaryAction)
            }
            Divider()
            statusBar
        }
        .frame(minWidth: 650, minHeight: 420)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                connectionMenu
            }
            ToolbarItem(placement: .primaryAction) {
                PageSizeMenu(model: model)
            }
            ToolbarItem(placement: .primaryAction) {
                Button("Search", systemImage: "magnifyingglass") {
                    open(id: "search")
                }
                .keyboardShortcut("f", modifiers: .command)
                .help("Search the directory (⌘F)")
            }
            ToolbarItem(placement: .primaryAction) {
                Button(model.inspectorVisible ? "Hide Inspector" : "Show Inspector", systemImage: "sidebar.right") {
                    model.inspectorVisible.toggle()
                }
                .help(model.inspectorVisible ? "Hide Inspector" : "Show Inspector")
            }
        }
        .sheet(isPresented: $model.connectionSheet) { ConnectionSheet(model: model, profiles: model.profiles) }
        .sheet(isPresented: $model.saveConnectionSheet) { SaveConnectionSheet(model: model) }
        .onChange(of: model.sessionID) {
            dismissWindow(id: "search")
            dismissWindow(id: "rootdse")
        }
        .onAppear {
            if !model.connected && !model.busy { model.showConnectionPicker() }
        }
    }

    private var connectionMenu: some View {
        Menu {
            Button("Connect to Server…") { model.showConnectionPicker() }
            if !model.profiles.all.isEmpty {
                Menu("Saved Connections") {
                    ForEach(model.profiles.all) { profile in
                        Button(profile.name) { model.choose(profile) }
                    }
                }
            }
            if model.connected {
                Divider()
                Button("Reconnect") { model.connect() }
                Button("Disconnect") { model.disconnect() }
            }
            Divider()
            Button("Save connection…") { model.prepareSaveConnection() }
                .disabled(!model.connected || model.busy)
        } label: {
            Label(model.domainLabel ?? "Connect", systemImage: "network")
        }
        .labelStyle(.iconOnly)
        .menuStyle(.button)
        .help("Directory connection")
    }

    private var directoryPane: some View {
        let open = openWindow
        return DirectoryOutline(model: model, showRootDSE: { open(id: "rootdse") })
    }

    private var statusBar: some View {
        HStack(spacing: 8) {
            if model.busy { ProgressView().controlSize(.small) }
            Text(model.status).font(.caption).lineLimit(2)
            Spacer()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
    }
}

@main struct DistinguishedApp: App {
    @StateObject private var model = DirectoryModel()

    var body: some Scene {
        Window("Distinguished", id: "main") { ContentView(model: model) }
            .commands {
                CommandGroup(after: .sidebar) {
                    Button(model.inspectorVisible ? "Hide Inspector" : "Show Inspector") {
                        model.inspectorVisible.toggle()
                    }
                }
            }
        Window("Search", id: "search") { SearchWindow(model: model) }
            .defaultSize(width: 950, height: 650)
            .restorationBehavior(.disabled)
        Window("RootDSE", id: "rootdse") { RootDSEWindow(model: model) }
            .defaultSize(width: 570, height: 650)
            .restorationBehavior(.disabled)
        WindowGroup("Binary Attribute", for: BinaryValue.self) { $value in
            if let value {
                BinaryAttributeViewer(value: value).navigationTitle(value.name)
            }
        }
        .defaultSize(width: 780, height: 560)
        .restorationBehavior(.disabled)
        .commandsRemoved()
    }
}
