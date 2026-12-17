import AppKit
import SwiftUI

enum ObjectKind: String, Decodable, Sendable {
    case domain, organizationalUnit, container, user, group, computer, referral, other

    init(from decoder: Decoder) throws {
        self = ObjectKind(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .other
    }

    var symbolName: String {
        switch self {
        case .computer: "desktopcomputer"
        case .group: "person.2.fill"
        case .user: "person.crop.circle.fill"
        case .domain: "network"
        case .organizationalUnit: "folder.fill"
        case .container: "folder"
        case .referral: "arrowshape.turn.up.right"
        case .other: "doc.text"
        }
    }

    var tint: NSColor {
        switch self {
        case .computer: .systemTeal
        case .group: .systemOrange
        case .user: .systemBlue
        case .domain: .systemGreen
        case .organizationalUnit: .systemYellow
        case .container, .referral, .other: .secondaryLabelColor
        }
    }
}

struct Entry: Decodable, Identifiable, Hashable, Sendable {
    let dn: String
    let attributes: [String: [String]]
    let label: String
    let kind: ObjectKind
    let isContainer: Bool
    let id: String

    private enum CodingKeys: String, CodingKey { case dn, attributes, label, kind, isContainer }

    init(dn: String, attributes: [String: [String]], label: String, kind: ObjectKind, isContainer: Bool) {
        self.dn = dn
        self.attributes = attributes
        self.label = label
        self.kind = kind
        self.isContainer = isContainer
        id = dn.lowercased()
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.init(dn: try container.decode(String.self, forKey: .dn),
                  attributes: try container.decode([String: [String]].self, forKey: .attributes),
                  label: try container.decode(String.self, forKey: .label),
                  kind: try container.decode(ObjectKind.self, forKey: .kind),
                  isContainer: try container.decode(Bool.self, forKey: .isContainer))
    }

    func value(_ name: String) -> String? {
        attributes.first { $0.key.caseInsensitiveCompare(name) == .orderedSame }?.value.first
    }

    static func == (lhs: Entry, rhs: Entry) -> Bool { lhs.id == rhs.id }
    func hash(into hasher: inout Hasher) { hasher.combine(id) }
}

struct AttributeSyntax: Codable, Equatable, Sendable {
    let oid: String
    let omSyntax: Int
    let singleValued: Bool
}

struct DecodedValue: Decodable, Sendable {
    let summary: String
    let details: [String]
    let raw: String
    let isStandardDecoded: Bool

    var isInterpreted: Bool { summary != raw || !details.isEmpty }
    var isBinary: Bool { raw.hasPrefix("base64:") }

    static func undecoded(_ raw: String) -> DecodedValue {
        DecodedValue(summary: raw, details: [], raw: raw, isStandardDecoded: false)
    }
}

struct SavedConnection: Codable, Identifiable, Equatable, Sendable {
    let id: UUID
    var name: String
    var server: String
    var username: String
    var pageSize: Int?
}

struct BinaryValue: Codable, Hashable {
    let name: String
    let value: String
}

@MainActor final class DirectoryNode {
    let entry: Entry
    private(set) var children: [DirectoryNode] = []
    var loaded = false
    var loading = false
    var hasMore = false
    var pagingFailed = false
    var truncated = false
    var pageSession: UInt64 = 0
    private(set) var generation = 0

    init(_ entry: Entry) { self.entry = entry }

    var id: String { entry.id }

    var showsPagingRow: Bool { entry.isContainer && (!loaded || loading || hasMore || pagingFailed || truncated) }

    func reset() {
        children = []
        loaded = false
        loading = false
        hasMore = false
        pagingFailed = false
        truncated = false
        pageSession = 0
        generation += 1
    }

    func append(_ entries: [Entry]) -> Range<Int> {
        let start = children.count
        let existing = Set(children.map { $0.id })
        children.append(contentsOf: entries.filter { !existing.contains($0.id) }.map(DirectoryNode.init))
        return start..<children.count
    }
}

enum TreeChange {
    case reset
    case changed(DirectoryNode, inserted: Range<Int>, pagingRowWasShown: Bool)
    case reloaded(DirectoryNode)
}

enum ResultLimit {
    static func parse(_ text: String) -> Int? {
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if value.isEmpty || value.caseInsensitiveCompare("All") == .orderedSame { return 0 }
        guard let number = Int(value), number > 0, number <= Int(Int32.max) else { return nil }
        return number
    }

    static func text(_ limit: Int) -> String { limit == 0 ? "All" : String(limit) }
}

@MainActor final class BinaryWindowAction {
    let open: (BinaryValue) -> Void
    init(_ open: @escaping (BinaryValue) -> Void) { self.open = open }
}

extension EnvironmentValues {
    @Entry var binaryWindowAction: BinaryWindowAction? = nil
}
