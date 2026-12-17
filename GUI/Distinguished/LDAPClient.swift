import Foundation
import CRustBridge

struct BackendError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

enum RustBridge {
    private struct Failure: Decodable { let error: String }

    static func call<T: Decodable>(_ type: T.Type, _ body: () -> UnsafeMutablePointer<CChar>?) throws -> T {
        guard let pointer = body() else { throw BackendError(message: "The backend returned no response") }
        defer { dl_free(pointer) }
        let data = Data(bytes: pointer, count: strlen(pointer))
        let decoder = JSONDecoder()
        if let failure = try? decoder.decode(Failure.self, from: data) { throw BackendError(message: failure.error) }
        return try decoder.decode(T.self, from: data)
    }

    static func withCStrings<R>(_ strings: [String], _ body: ([UnsafePointer<CChar>?]) throws -> R) rethrows -> R {
        let copies = strings.map { strdup($0) }
        defer {
            for copy in copies {
                if let copy { memset(copy, 0, strlen(copy)); free(copy) }
            }
        }
        return try body(copies.map { $0.map { UnsafePointer($0) } })
    }
}

struct LDAPClient: Sendable {
    enum Scope: Int32, Sendable { case base = 0, oneLevel = 1, subtree = 2 }

    struct Page: Decodable, Sendable {
        let entries: [Entry]
        let session: UInt64
        let hasMore: Bool
        let truncated: Bool
    }

    struct QueryResult: Decodable, Sendable {
        let entries: [Entry]
        let truncated: Bool
    }

    private struct SchemaList: Decodable { let attributes: [String: AttributeSyntax] }

    let server: String
    let username: String
    let password: String

    private static func offMainActor<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
        try await Task.detached(priority: .userInitiated) { try work() }.value
    }

    func query(base: String, scope: Scope, filter: String, pageSize: Int, maximum: Int = 0) async throws -> QueryResult {
        try await Self.offMainActor { [self] in
            try RustBridge.withCStrings([server, username, password, base, filter]) { c in
                try RustBridge.call(QueryResult.self) {
                    dl_query(c[0], c[1], c[2], c[3], c[4], scope.rawValue, Int32(clamping: pageSize), Int32(clamping: maximum))
                }
            }
        }
    }

    func readEntry(dn: String) async throws -> Entry {
        try await Self.offMainActor { [self] in
            try RustBridge.withCStrings([server, username, password, dn]) { c in
                try RustBridge.call(Entry.self) { dl_read_entry(c[0], c[1], c[2], c[3]) }
            }
        }
    }

    func disconnect() {
        RustBridge.withCStrings([server, username]) { c in dl_disconnect(c[0], c[1]) }
    }

    func startPage(base: String, pageSize: Int) async throws -> Page {
        try await Self.offMainActor { [self] in
            try RustBridge.withCStrings([server, username, password, base]) { c in
                try RustBridge.call(Page.self) { dl_page_start(c[0], c[1], c[2], c[3], Int32(clamping: pageSize)) }
            }
        }
    }

    static func nextPage(_ session: UInt64) async throws -> Page {
        try await offMainActor { try RustBridge.call(Page.self) { dl_page_next(session) } }
    }

    static func closePage(_ session: UInt64) {
        if session != 0 { dl_page_close(session) }
    }

    func loadSchema() async throws -> [String: AttributeSyntax] {
        try await Self.offMainActor { [self] in
            try RustBridge.withCStrings([server, username, password]) { c in
                try RustBridge.call(SchemaList.self) { dl_load_schema(c[0], c[1], c[2]) }
            }.attributes
        }
    }

    func setTLSException(_ enabled: Bool) {
        RustBridge.withCStrings([server, username]) { c in dl_set_tls_exception(c[0], c[1], enabled) }
    }

    static func decode(name: String, value: String, syntax: AttributeSyntax?) -> DecodedValue {
        let strings = [name, value] + (syntax.map { [$0.oid] } ?? [])
        let decoded = try? RustBridge.withCStrings(strings) { c in
            try RustBridge.call(DecodedValue.self) { dl_decode_attribute(c[0], c[1], c.count > 2 ? c[2] : nil) }
        }
        return decoded ?? .undecoded(value)
    }
}

enum ProfileStorage {
    private struct ProfileList: Decodable { let profiles: [SavedConnection] }
    private struct Empty: Decodable {}

    static func load() throws -> [SavedConnection] {
        try RustBridge.call(ProfileList.self) { dl_profiles_load() }.profiles
    }

    static func save(_ profiles: [SavedConnection]) throws {
        let json = String(decoding: try JSONEncoder().encode(profiles), as: UTF8.self)
        _ = try RustBridge.withCStrings([json]) { c in
            try RustBridge.call(Empty.self) { dl_profiles_save(c[0]) }
        }
    }
}
