import AppKit
import SwiftUI

struct SearchWindow: View {
    @ObservedObject var model: DirectoryModel
    @Environment(\.openWindow) private var openWindow
    @State private var limitText = "All"
    @State private var inspectorVisible = true
    @FocusState private var editingLimit: Bool

    private func applyLimit() {
        if let limit = ResultLimit.parse(limitText) { model.search.limit = limit }
        limitText = ResultLimit.text(model.search.limit)
    }

    private func runSearch() {
        applyLimit()
        model.runSearch()
    }

    var body: some View {
        let open = openWindow
        VStack(alignment: .leading, spacing: 12) {
            Text("Base DN").font(.caption).foregroundStyle(.secondary)
            TextField("Search base", text: $model.search.base)
            HStack {
                TextField("LDAP filter", text: $model.search.filter)
                    .onSubmit(runSearch)
                Picker("Scope", selection: $model.search.scope) {
                    Text("Base").tag(LDAPClient.Scope.base)
                    Text("One level").tag(LDAPClient.Scope.oneLevel)
                    Text("Subtree").tag(LDAPClient.Scope.subtree)
                }
                .fixedSize()
                Button("Search", action: runSearch)
                    .keyboardShortcut(.defaultAction)
                    .disabled(model.searching || !model.connected)
            }
            HStack {
                PageSizeMenu(model: model)
                Spacer(minLength: 16)
                Text("Results limit")
                TextField("All", text: $limitText)
                    .frame(width: 95)
                    .focused($editingLimit)
                    .onSubmit(applyLimit)
                    .onChange(of: editingLimit) { _, focused in if !focused { applyLimit() } }
                    .help("All retrieves results until the server finishes; enter a positive number to limit the search")
            }
            Divider()
            HStack {
                Text("Results (\(model.searchResults.count))").font(.headline)
                if model.searching { ProgressView().controlSize(.small) }
            }
            BrowserSplit(dividerKey: "SearchWindow", inspectorVisible: $inspectorVisible) {
                List(model.searchResults, selection: $model.searchSelectionID) { entry in
                    Label(entry.label, systemImage: entry.kind.symbolName)
                        .help(entry.dn)
                }
                .listStyle(.plain)
            } inspector: {
                AttributeInspector(model: model, entry: model.searchSelected)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .layoutPriority(1)
        }
        .textFieldStyle(.roundedBorder)
        .padding(16)
        .environment(\.binaryWindowAction, BinaryWindowAction { open(value: $0) })
        .onAppear { limitText = ResultLimit.text(model.search.limit) }
    }
}

struct RootDSEWindow: View {
    @ObservedObject var model: DirectoryModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        let open = openWindow
        VStack(spacing: 0) {
            HStack {
                Text(model.domainLabel ?? model.settings.server).font(.headline)
                Spacer()
                if model.rootDSELoading { ProgressView().controlSize(.small) }
                Button { model.refreshRootDSE() } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                    .disabled(!model.connected || model.rootDSELoading)
                    .help("Refresh RootDSE attributes")
            }
            .padding(12)
            if let error = model.rootDSEError {
                Text(error).foregroundStyle(.red).padding(.horizontal, 12).padding(.bottom, 8)
            }
            Divider()
            if model.rootDSE != nil {
                AttributeInspector(model: model, entry: model.rootDSE)
            } else {
                VStack(spacing: 12) {
                    Image(systemName: "network").font(.largeTitle).foregroundStyle(.secondary)
                    Text("No RootDSE Data").font(.headline)
                    Text("Connect to inspect server attributes.").foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(minWidth: 450, minHeight: 440)
        .environment(\.binaryWindowAction, BinaryWindowAction { open(value: $0) })
    }
}

struct BinaryAttributeViewer: View {
    let value: BinaryValue
    private let data: Data

    init(value: BinaryValue) {
        self.value = value
        data = Data(base64Encoded: String(value.value.dropFirst("base64:".count))) ?? Data()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                VStack(alignment: .leading) {
                    Text(value.name).font(.title2.weight(.semibold))
                    Text("\(data.count) bytes").foregroundStyle(.secondary)
                }
                Spacer()
                Button("Copy Base64") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(data.base64EncodedString(), forType: .string)
                }
                Button("Save Binary…", action: save)
            }
            Divider()
            HexTextView(data: data)
        }
        .padding(16)
        .frame(minWidth: 620, minHeight: 440)
    }

    private func save() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = value.name + ".bin"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do { try data.write(to: url, options: .atomic) }
        catch { NSAlert(error: error).runModal() }
    }
}

private struct HexTextView: NSViewRepresentable {
    let data: Data

    final class Coordinator { var shown: Data? }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        if let view = scroll.documentView as? NSTextView {
            view.isEditable = false
            view.isRichText = false
            view.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard context.coordinator.shown != data, let view = scroll.documentView as? NSTextView else { return }
        context.coordinator.shown = data
        view.string = Self.dump(data)
    }

    private static let digits = Array("0123456789ABCDEF".utf8)

    static func dump(_ data: Data) -> String {
        let bytes = [UInt8](data)
        var out: [UInt8] = []
        out.reserveCapacity((bytes.count / 16 + 1) * 79)
        var offset = 0
        while offset < bytes.count {
            if offset > 0 { out.append(10) }
            for shift in stride(from: 28, through: 0, by: -4) { out.append(digits[(offset >> shift) & 0xF]) }
            out.append(contentsOf: [32, 32])
            let end = min(offset + 16, bytes.count)
            for index in offset..<(offset + 16) {
                if index < end {
                    out.append(digits[Int(bytes[index] >> 4)])
                    out.append(digits[Int(bytes[index] & 0xF)])
                } else {
                    out.append(contentsOf: [32, 32])
                }
                if index < offset + 15 { out.append(32) }
            }
            out.append(contentsOf: [32, 32])
            for index in offset..<end { out.append((32...126).contains(bytes[index]) ? bytes[index] : 46) }
            offset += 16
        }
        return String(decoding: out, as: UTF8.self)
    }
}
