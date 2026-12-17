import AppKit
import SwiftUI

struct DirectoryOutline: NSViewRepresentable {
    @ObservedObject var model: DirectoryModel
    let showRootDSE: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(model: model) }

    func makeNSView(context: Context) -> NSScrollView {
        context.coordinator.showRootDSE = showRootDSE
        return context.coordinator.makeScrollView()
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.showRootDSE = showRootDSE
        context.coordinator.syncSelection()
    }

    static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
        coordinator.detach()
    }

    @MainActor final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate, NSMenuDelegate {
        private let model: DirectoryModel
        var showRootDSE: () -> Void = {}
        private weak var outline: NSOutlineView?
        private let menu = NSMenu()
        private var pagingRows: [String: PagingRow] = [:]
        private var observers: [NSObjectProtocol] = []
        private var selectedID: String?
        private var expanded: [ObjectIdentifier: DirectoryNode] = [:]
        private var labelWidths: [String: CGFloat] = [:]
        private static let labelAttributes: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: NSFont.systemFontSize)]

        init(model: DirectoryModel) {
            self.model = model
            super.init()
            menu.delegate = self
            model.treeObserver = { [weak self] change in self?.apply(change) }
        }

        func makeScrollView() -> NSScrollView {
            let outline = NSOutlineView()
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Directory"))
            column.resizingMask = []
            column.minWidth = 1
            outline.addTableColumn(column)
            outline.outlineTableColumn = column
            outline.headerView = nil
            outline.dataSource = self
            outline.delegate = self
            outline.target = self
            outline.doubleAction = #selector(doubleClick(_:))
            outline.menu = menu
            let scroll = NSScrollView()
            scroll.hasVerticalScroller = true
            scroll.hasHorizontalScroller = false
            scroll.autohidesScrollers = true
            scroll.documentView = outline
            self.outline = outline
            let clip = scroll.contentView
            clip.postsBoundsChangedNotifications = true
            clip.postsFrameChangedNotifications = true
            observers = [
                NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: clip, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.prefetchVisiblePages() }
                },
                NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: clip, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.sizeColumnToContents() }
                },
            ]
            outline.reloadData()
            return scroll
        }

        func detach() {
            observers.forEach(NotificationCenter.default.removeObserver)
            observers.removeAll()
            model.treeObserver = nil
            outline?.dataSource = nil
            outline?.delegate = nil
        }


        private func apply(_ change: TreeChange) {
            guard let outline else { return }
            switch change {
            case .reset:
                pagingRows.removeAll()
                expanded.removeAll()
                labelWidths.removeAll()
                selectedID = nil
                outline.reloadData()
                syncSelection()
                sizeColumnToContents()
            case let .reloaded(node):
                guard outline.row(forItem: node) >= 0 else { return }
                outline.reloadItem(node, reloadChildren: true)
                sizeColumnToContents()
            case let .changed(node, inserted, wasShown):
                guard outline.row(forItem: node) >= 0 else { return }
                guard outline.isItemExpanded(node) else { return }
                outline.beginUpdates()
                if !inserted.isEmpty {
                    outline.insertItems(at: IndexSet(integersIn: inserted), inParent: node, withAnimation: [])
                }
                let pagingIndex = IndexSet(integer: node.children.count)
                switch (wasShown, node.showsPagingRow) {
                case (true, false):
                    outline.removeItems(at: pagingIndex, inParent: node, withAnimation: [])
                    pagingRows[node.id] = nil
                case (false, true):
                    outline.insertItems(at: pagingIndex, inParent: node, withAnimation: [])
                case (true, true):
                    if let row = pagingRows[node.id] { outline.reloadItem(row) }
                case (false, false):
                    break
                }
                outline.endUpdates()
                sizeColumnToContents()
                prefetchVisiblePages()
            }
        }

        func syncSelection() {
            guard let outline, let id = model.selected?.id, id != selectedID else { return }
            guard let row = (0..<outline.numberOfRows).first(where: { (outline.item(atRow: $0) as? DirectoryNode)?.id == id }) else { return }
            selectedID = id
            outline.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        }


        func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
            guard let node = item as? DirectoryNode else { return model.roots.count }
            guard node.entry.isContainer else { return 0 }
            return node.children.count + (node.showsPagingRow ? 1 : 0)
        }

        func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
            guard let node = item as? DirectoryNode else { return model.roots[index] }
            if index < node.children.count { return node.children[index] }
            if let row = pagingRows[node.id] { return row }
            let row = PagingRow(parent: node)
            pagingRows[node.id] = row
            return row
        }

        func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
            (item as? DirectoryNode)?.entry.isContainer == true
        }


        func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
            let id = NSUserInterfaceItemIdentifier("DirectoryCell")
            let cell = (outlineView.makeView(withIdentifier: id, owner: nil) as? DirectoryCell) ?? DirectoryCell(identifier: id)
            guard let image = cell.imageView, let label = cell.textField else { return cell }
            cell.showsSpinner = false
            if let node = item as? DirectoryNode {
                label.stringValue = node.entry.label
                image.image = NSImage(systemSymbolName: node.entry.kind.symbolName, accessibilityDescription: nil)
                image.contentTintColor = node.entry.kind.tint
            } else if let paging = item as? PagingRow {
                let parent = paging.parent
                let loading = !parent.pagingFailed && (parent.loading || !parent.loaded)
                label.stringValue = Self.pagingText(parent)
                image.image = parent.pagingFailed ? NSImage(systemSymbolName: "exclamationmark.circle", accessibilityDescription: nil) : nil
                image.contentTintColor = .secondaryLabelColor
                cell.showsSpinner = loading
            }
            return cell
        }

        private static func pagingText(_ parent: DirectoryNode) -> String {
            if parent.pagingFailed { return "Unable to load (double-click to retry)" }
            if parent.loading || !parent.loaded { return "Loading…" }
            return parent.hasMore ? "More objects" : "Not all objects shown (server size limit)"
        }

        func outlineViewSelectionDidChange(_ notification: Notification) {
            guard let outline, let node = outline.item(atRow: outline.selectedRow) as? DirectoryNode else { return }
            selectedID = node.id
            model.select(node.entry)
        }

        func outlineViewItemDidExpand(_ notification: Notification) {
            guard let node = notification.userInfo?["NSObject"] as? DirectoryNode else { return }
            expanded[ObjectIdentifier(node)] = node
            model.expand(node)
            loadExpandedDescendants(of: node)
            sizeColumnToContents()
            prefetchVisiblePages()
        }

        private func loadExpandedDescendants(of node: DirectoryNode) {
            guard let outline else { return }
            for child in node.children where outline.isItemExpanded(child) {
                model.expand(child)
                loadExpandedDescendants(of: child)
            }
        }

        func outlineViewItemDidCollapse(_ notification: Notification) {
            if let node = notification.userInfo?["NSObject"] as? DirectoryNode {
                expanded[ObjectIdentifier(node)] = nil
                model.collapse(node)
            }
            sizeColumnToContents()
        }

        @objc private func doubleClick(_ sender: Any?) {
            guard let outline, outline.clickedRow >= 0 else { return }
            let item = outline.item(atRow: outline.clickedRow)
            if let paging = item as? PagingRow {
                paging.parent.pagingFailed ? model.retryPage(paging.parent) : model.loadMore(paging.parent)
            } else if let node = item as? DirectoryNode, node.entry.isContainer {
                outline.isItemExpanded(node) ? outline.collapseItem(node) : outline.expandItem(node)
            }
        }


        func menuNeedsUpdate(_ menu: NSMenu) {
            menu.removeAllItems()
            guard let outline, outline.clickedRow >= 0,
                  let node = outline.item(atRow: outline.clickedRow) as? DirectoryNode else { return }
            if node === model.roots.first, model.rootDSE != nil {
                menu.addItem(menuItem("View RootDSE…", #selector(openRootDSE), nil))
            }
            menu.addItem(menuItem("Copy Distinguished Name", #selector(copyText(_:)), node.entry.dn))
            menu.addItem(menuItem("Copy Name", #selector(copyText(_:)), node.entry.label))
        }

        private func menuItem(_ title: String, _ action: Selector, _ value: String?) -> NSMenuItem {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            item.representedObject = value
            return item
        }

        @objc private func openRootDSE() { showRootDSE() }

        @objc private func copyText(_ item: NSMenuItem) {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(item.representedObject as? String ?? "", forType: .string)
        }


        private func width(of label: String) -> CGFloat {
            (label as NSString).size(withAttributes: Self.labelAttributes).width
        }

        private func sizeColumnToContents() {
            guard let outline, let column = outline.outlineTableColumn, let scroll = outline.enclosingScrollView else { return }
            var widest: CGFloat = 0
            for row in 0..<outline.numberOfRows {
                let item = outline.item(atRow: row)
                let labelWidth: CGFloat
                if let node = item as? DirectoryNode {
                    if let cached = labelWidths[node.id] {
                        labelWidth = cached
                    } else {
                        labelWidth = width(of: node.entry.label)
                        labelWidths[node.id] = labelWidth
                    }
                } else if let paging = item as? PagingRow {
                    labelWidth = width(of: Self.pagingText(paging.parent))
                } else { continue }
                let depth = CGFloat(outline.level(forRow: row) + 1)
                widest = max(widest, labelWidth + depth * outline.indentationPerLevel + 43)
            }
            let viewport = scroll.contentView.bounds.width
            guard viewport > 0 else { return }
            let target = ceil(max(viewport, widest))
            let overflow = widest > viewport + 1
            if abs(column.width - target) > 1 { column.width = target }
            if scroll.hasHorizontalScroller != overflow {
                scroll.hasHorizontalScroller = overflow
                scroll.tile()
            }
        }

        private func prefetchVisiblePages() {
            guard let outline, outline.numberOfRows > 0 else { return }
            let visible = outline.rows(in: outline.visibleRect)
            guard visible.length > 0 else { return }
            let lastVisible = min(outline.numberOfRows - 1, visible.location + visible.length - 1)
            let pageSize = max(1, model.settings.pageSize)
            for node in expanded.values where node.hasMore && !node.loading && !node.pagingFailed && !node.children.isEmpty {
                let pageStart = max(0, node.children.count - pageSize)
                let threshold = pageStart + (node.children.count - pageStart) / 2
                let row = outline.row(forItem: node.children[threshold])
                if row >= 0 && lastVisible >= row { model.loadMore(node) }
            }
        }
    }
}

private final class DirectoryCell: NSTableCellView {
    private let spinner = NSProgressIndicator()

    var showsSpinner = false {
        didSet {
            guard showsSpinner != oldValue else { return }
            showsSpinner ? spinner.startAnimation(nil) : spinner.stopAnimation(nil)
        }
    }

    init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        let icon = NSImageView()
        icon.translatesAutoresizingMaskIntoConstraints = false
        icon.imageScaling = .scaleProportionallyDown
        let label = NSTextField(labelWithString: "")
        label.translatesAutoresizingMaskIntoConstraints = false
        label.lineBreakMode = .byTruncatingTail
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        spinner.translatesAutoresizingMaskIntoConstraints = false
        addSubview(icon)
        addSubview(spinner)
        addSubview(label)
        imageView = icon
        textField = label
        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 3),
            icon.centerYAnchor.constraint(equalTo: centerYAnchor),
            icon.widthAnchor.constraint(equalToConstant: 17),
            icon.heightAnchor.constraint(equalToConstant: 17),
            spinner.centerXAnchor.constraint(equalTo: icon.centerXAnchor),
            spinner.centerYAnchor.constraint(equalTo: icon.centerYAnchor),
            label.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 6),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override func prepareForReuse() {
        super.prepareForReuse()
        showsSpinner = false
    }
}

private final class PagingRow: NSObject {
    let parent: DirectoryNode
    init(parent: DirectoryNode) { self.parent = parent }
}
