import XCTest
@testable import Distinguished

final class ResultLimitTests: XCTestCase {
    func testAllAndEmptyMeanNoLimit() {
        XCTAssertEqual(ResultLimit.parse("All"), 0)
        XCTAssertEqual(ResultLimit.parse(" all "), 0)
        XCTAssertEqual(ResultLimit.parse(""), 0)
    }

    func testPositiveLimit() {
        XCTAssertEqual(ResultLimit.parse("5000"), 5000)
    }

    func testInvalidLimitsAreRejected() {
        XCTAssertNil(ResultLimit.parse("0"))
        XCTAssertNil(ResultLimit.parse("-3"))
        XCTAssertNil(ResultLimit.parse("many"))
        XCTAssertNil(ResultLimit.parse("99999999999"))
    }

    func testText() {
        XCTAssertEqual(ResultLimit.text(0), "All")
        XCTAssertEqual(ResultLimit.text(25), "25")
    }
}

final class EntryDecodingTests: XCTestCase {
    private func decode(_ json: String) throws -> Entry {
        try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    }

    func testUsesBackendClassification() throws {
        let entry = try decode(#"{"dn":"CN=PC1,DC=x","attributes":{"name":["PC1"]},"label":"PC1","kind":"computer","isContainer":false}"#)
        XCTAssertEqual(entry.kind, .computer)
        XCTAssertEqual(entry.label, "PC1")
        XCTAssertFalse(entry.isContainer)
        XCTAssertEqual(entry.value("NAME"), "PC1")
    }

    func testUnknownKindFallsBackToOther() throws {
        XCTAssertEqual(try decode(#"{"dn":"CN=a","attributes":{},"label":"a","kind":"future","isContainer":false}"#).kind, .other)
    }
}

@MainActor final class DirectoryNodeTests: XCTestCase {
    private func entry(_ dn: String, container: Bool = false) -> Entry {
        Entry(dn: dn, attributes: [:], label: dn, kind: container ? .container : .user, isContainer: container)
    }

    func testAppendSkipsDuplicatesAndReportsInsertedRange() {
        let node = DirectoryNode(entry("OU=A", container: true))
        XCTAssertEqual(node.append([entry("CN=1"), entry("CN=2")]), 0..<2)
        XCTAssertEqual(node.append([entry("cn=2"), entry("CN=3")]), 2..<3)
        XCTAssertEqual(node.children.map { $0.entry.dn }, ["CN=1", "CN=2", "CN=3"])
    }

    func testResetForgetsChildrenAndAdvancesGeneration() {
        let node = DirectoryNode(entry("OU=A", container: true))
        _ = node.append([entry("CN=1")])
        node.loaded = true
        node.pageSession = 7
        node.truncated = true
        let generation = node.generation
        node.reset()
        XCTAssertTrue(node.children.isEmpty)
        XCTAssertFalse(node.loaded)
        XCTAssertEqual(node.pageSession, 0)
        XCTAssertFalse(node.truncated)
        XCTAssertEqual(node.generation, generation + 1)
    }

    func testTruncatedContainerKeepsItsStatusRow() {
        let node = DirectoryNode(entry("OU=A", container: true))
        node.loaded = true
        node.truncated = true
        XCTAssertTrue(node.showsPagingRow)
    }

    func testPagingRowFollowsLoadingState() {
        let node = DirectoryNode(entry("OU=A", container: true))
        XCTAssertTrue(node.showsPagingRow)
        node.loaded = true
        XCTAssertFalse(node.showsPagingRow)
        node.hasMore = true
        XCTAssertTrue(node.showsPagingRow)
        XCTAssertFalse(DirectoryNode(entry("CN=leaf")).showsPagingRow)
    }
}

final class SavedConnectionTests: XCTestCase {
    func testEncodedProfileHasNoPassword() throws {
        let profile = SavedConnection(id: UUID(), name: "Prod", server: "ldaps://dc:636", username: "REALM\\u", pageSize: 200)
        let object = try JSONSerialization.jsonObject(with: JSONEncoder().encode(profile)) as? [String: Any]
        XCTAssertEqual(Set(object.map { Array($0.keys) } ?? []), ["id", "name", "server", "username", "pageSize"])
    }
}

final class BackendBridgeTests: XCTestCase {
    func testDecodingFollowsSchemaSyntax() {
        let boolean = AttributeSyntax(oid: "2.5.5.8", omSyntax: 1, singleValued: true)
        XCTAssertEqual(LDAPClient.decode(name: "anything", value: "TRUE", syntax: boolean).summary, "Yes")
        let plain = LDAPClient.decode(name: "anything", value: "TRUE", syntax: nil)
        XCTAssertEqual(plain.summary, "TRUE")
        XCTAssertFalse(plain.isInterpreted)
    }

    func testQueryRequiresLDAPS() async {
        do {
            _ = try await LDAPClient(server: "ldap://dc", username: "u", password: "p")
                .query(base: "", scope: .base, filter: "(objectClass=*)", pageSize: 10)
            XCTFail("Expected an error")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("ldaps://"))
        }
    }

    func testUnknownPagingSessionIsAnError() async {
        do {
            _ = try await LDAPClient.nextPage(9_876_543)
            XCTFail("Expected an error")
        } catch {
            XCTAssertEqual(error.localizedDescription, "Paging session expired")
        }
        LDAPClient.closePage(9_876_543)
    }
}

final class AttributeInspectorTests: XCTestCase {
    func testSchemaNameDropsAttributeOptions() {
        XCTAssertEqual(AttributeInspector.schemaName("userCertificate;binary"), "usercertificate")
        XCTAssertEqual(AttributeInspector.schemaName("cn;lang-en;phonetic"), "cn")
        XCTAssertEqual(AttributeInspector.schemaName("whenCreated"), "whencreated")
        XCTAssertEqual(AttributeInspector.schemaName(""), "")
    }
}

final class ReferralTests: XCTestCase {
    func testReferralKindDecodes() throws {
        let json = #"{"dn":"DC=DomainDnsZones,DC=example,DC=com","attributes":{"ref":["ldap://dc.example.com/DC=DomainDnsZones,DC=example,DC=com"]},"label":"DomainDnsZones.example.com","kind":"referral","isContainer":false}"#
        let entry = try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
        XCTAssertEqual(entry.kind, .referral)
        XCTAssertFalse(entry.isContainer)
    }
}
