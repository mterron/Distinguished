import AppKit
import SwiftUI

@MainActor private enum DecodeCache {
    private static var values: [String: DecodedValue] = [:]

    static func decode(name: String, value: String, syntax: AttributeSyntax?) -> DecodedValue {
        let key = (syntax?.oid ?? "") + "\u{0}" + value
        if let cached = values[key] { return cached }
        if values.count >= 20_000 { values.removeAll(keepingCapacity: true) }
        let decoded = LDAPClient.decode(name: name, value: value, syntax: syntax)
        values[key] = decoded
        return decoded
    }
}

private func copyToPasteboard(_ text: String) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
}

struct AttributeInspector: View {
    @ObservedObject var model: DirectoryModel
    let entry: Entry?
    var loading = false

    nonisolated static func schemaName(_ attribute: String) -> String {
        (attribute.split(separator: ";", maxSplits: 1).first.map(String.init) ?? attribute).lowercased()
    }

    private struct Row: Identifiable {
        let name: String
        let values: [DecodedValue]
        var id: String { name }
    }

    private func rows(for entry: Entry) -> (rows: [Row], hidden: Int) {
        var hidden = 0
        let filter = model.attributeFilter
        let rows = entry.attributes.compactMap { name, raws -> Row? in
            let syntax = model.attributeSchema[Self.schemaName(name)]
            let decoded = raws.map { DecodeCache.decode(name: name, value: $0, syntax: syntax) }
            let opaque = decoded.filter { $0.isBinary && !$0.isStandardDecoded }.count
            hidden += opaque
            let values = model.showBinaryAttributes ? decoded : decoded.filter { !$0.isBinary || $0.isStandardDecoded }
            guard !values.isEmpty else { return nil }
            if !filter.isEmpty, !name.localizedCaseInsensitiveContains(filter),
               !values.contains(where: { $0.summary.localizedCaseInsensitiveContains(filter) || $0.raw.localizedCaseInsensitiveContains(filter) }) {
                return nil
            }
            return Row(name: name, values: values)
        }.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        return (rows, hidden)
    }

    var body: some View {
        if let entry {
            let content = rows(for: entry)
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .top, spacing: 9) {
                        Image(systemName: entry.kind.symbolName)
                            .font(.title2).foregroundStyle(Color(nsColor: entry.kind.tint))
                            .frame(width: 34, height: 34, alignment: .top)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(entry.label).font(.title3).bold().lineLimit(1)
                            Text(entry.dn.isEmpty ? "RootDSE" : entry.dn)
                                .font(.caption).foregroundStyle(.secondary)
                                .lineLimit(2).textSelection(.enabled)
                        }
                        Spacer(minLength: 0)
                        Button { copyToPasteboard(entry.dn) } label: { Image(systemName: "doc.on.doc") }
                            .help("Copy distinguished name")
                            .accessibilityLabel("Copy distinguished name")
                    }
                    HStack(spacing: 10) {
                        Image(systemName: "line.3.horizontal.decrease").foregroundStyle(.secondary)
                        TextField("Filter attributes", text: $model.attributeFilter).textFieldStyle(.plain)
                        if !model.attributeFilter.isEmpty {
                            Button { model.attributeFilter = "" } label: { Image(systemName: "xmark.circle.fill") }
                                .buttonStyle(.plain).foregroundStyle(.secondary)
                                .accessibilityLabel("Clear filter")
                        }
                        if content.hidden > 0 || model.showBinaryAttributes {
                            Button(model.showBinaryAttributes ? "Hide Binary" : "Show Binary (\(content.hidden))") {
                                model.showBinaryAttributes.toggle()
                            }
                            .controlSize(.small)
                        }
                    }
                    .padding(8)
                    .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 8))
                }
                .padding(12)
                Divider()
                if let schemaStatus = model.schemaStatus, model.attributeSchema.isEmpty {
                    Text(schemaStatus).font(.caption).foregroundStyle(.secondary).padding(.horizontal, 12)
                }
                HStack(alignment: .top, spacing: 12) {
                    Text("ATTRIBUTE").frame(width: 195, alignment: .leading)
                    Text("VALUE")
                    Spacer(minLength: 0)
                }
                .font(.caption2.weight(.semibold)).foregroundStyle(.secondary)
                .padding(.horizontal, 12).padding(.vertical, 7)
                Divider()
                if loading {
                    VStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Loading attributes…").font(.caption).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    List(content.rows) { row in
                        HStack(alignment: .top, spacing: 12) {
                            Text(row.name)
                                .font(.system(.callout, design: .monospaced))
                                .lineLimit(1).truncationMode(.middle)
                                .frame(width: 195, alignment: .leading)
                                .contextMenu { nameMenu(row, entry: entry) }
                            VStack(alignment: .leading, spacing: 5) {
                                ForEach(Array(row.values.enumerated()), id: \.offset) { _, value in
                                    AttributeValueView(name: row.name, value: value)
                                        .contextMenu {
                                            Button("Copy Value") { copyToPasteboard(value.summary) }
                                            Button("Copy Raw Value") { copyToPasteboard(value.raw) }
                                            nameMenu(row, entry: entry)
                                        }
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .padding(.vertical, 3)
                        .listRowInsets(EdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12))
                        .listRowSeparator(.visible, edges: .bottom)
                    }
                    .listStyle(.plain)
                    .frame(maxHeight: .infinity)
                }
            }
        } else {
            VStack(spacing: 10) {
                Image(systemName: "square.text.square").font(.largeTitle).foregroundStyle(.secondary)
                Text("Select a directory object").font(.headline)
                Text("Its attributes will appear here.").font(.caption).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder
    private func nameMenu(_ row: Row, entry: Entry) -> some View {
        Button("Copy Attribute Name") { copyToPasteboard(row.name) }
        Button("Copy All Values") { copyToPasteboard((entry.attributes[row.name] ?? []).joined(separator: "\n")) }
    }
}

struct AttributeValueView: View {
    let name: String
    let value: DecodedValue
    @Environment(\.binaryWindowAction) private var binaryWindowAction

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(value.summary).font(.system(.callout, design: .monospaced))
            if !value.details.isEmpty {
                Text(value.details.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
            }
            if value.isBinary {
                Button("View Binary…") { binaryWindowAction?.open(BinaryValue(name: name, value: value.raw)) }
                    .buttonStyle(.link)
            } else if value.isInterpreted {
                Text(value.raw).font(.system(.caption2, design: .monospaced)).foregroundStyle(.secondary)
            }
        }
    }
}
