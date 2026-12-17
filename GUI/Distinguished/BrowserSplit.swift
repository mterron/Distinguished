import AppKit
import SwiftUI

struct BrowserSplit<Tree: View, Inspector: View>: NSViewControllerRepresentable {
    let dividerKey: String
    @Binding var inspectorVisible: Bool
    @ViewBuilder let tree: Tree
    @ViewBuilder let inspector: Inspector

    private func filled(_ view: some View) -> AnyView {
        AnyView(view.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading))
    }

    func makeNSViewController(context: Context) -> BrowserSplitController {
        BrowserSplitController(tree: filled(tree), inspector: filled(inspector))
    }

    func updateNSViewController(_ controller: BrowserSplitController, context: Context) {
        controller.update(tree: filled(tree), inspector: filled(inspector),
                          dividerKey: dividerKey, inspectorVisible: $inspectorVisible)
    }
}

final class BrowserSplitController: NSSplitViewController {
    private static let inspectorMinimumWidth: CGFloat = 250
    private let treeHost: NSHostingController<AnyView>
    private let inspectorHost: NSHostingController<AnyView>
    private let inspectorItem: NSSplitViewItem
    private var inspectorVisible: Binding<Bool>?
    private var dividerKey = ""
    private var restorePending = false
    private var applyingPosition = false

    init(tree: AnyView, inspector: AnyView) {
        let treeHost = NSHostingController(rootView: tree)
        let inspectorHost = NSHostingController(rootView: inspector)
        treeHost.sizingOptions = []
        inspectorHost.sizingOptions = []
        self.treeHost = treeHost
        self.inspectorHost = inspectorHost
        inspectorItem = NSSplitViewItem(viewController: inspectorHost)
        super.init(nibName: nil, bundle: nil)
        let treeItem = NSSplitViewItem(viewController: treeHost)
        treeItem.minimumThickness = 150
        treeItem.canCollapse = false
        inspectorItem.minimumThickness = Self.inspectorMinimumWidth
        inspectorItem.canCollapse = true
        addSplitViewItem(treeItem)
        addSplitViewItem(inspectorItem)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override func viewDidLoad() {
        super.viewDidLoad()
        splitView.isVertical = true
        splitView.dividerStyle = .thin
    }

    private static func storageKey(_ dividerKey: String) -> String { "Distinguished.BrowserDividerFraction." + dividerKey }

    private var storedFraction: Double? {
        let value = UserDefaults.standard.object(forKey: Self.storageKey(dividerKey)) as? Double
        return value.flatMap { $0.isFinite && $0 > 0 && $0 < 1 ? $0 : nil }
    }

    func update(tree: AnyView, inspector: AnyView, dividerKey: String, inspectorVisible: Binding<Bool>) {
        treeHost.rootView = tree
        inspectorHost.rootView = inspector
        self.inspectorVisible = inspectorVisible
        if inspectorItem.isCollapsed == inspectorVisible.wrappedValue {
            inspectorItem.animator().isCollapsed = !inspectorVisible.wrappedValue
        }
        if self.dividerKey != dividerKey {
            self.dividerKey = dividerKey
            restorePending = !dividerKey.isEmpty
            restorePosition()
        }
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        restorePosition()
    }

    private func restorePosition() {
        guard restorePending, splitView.bounds.width > 0, !inspectorItem.isCollapsed else { return }
        restorePending = false
        setTreeWidth(splitView.bounds.width * (storedFraction ?? (1.0 / 3.0)))
    }

    private func setTreeWidth(_ width: CGFloat) {
        applyingPosition = true
        splitView.setPosition(width, ofDividerAt: 0)
        applyingPosition = false
    }

    override func splitViewDidResizeSubviews(_ notification: Notification) {
        super.splitViewDidResizeSubviews(notification)
        if let inspectorVisible, inspectorVisible.wrappedValue == inspectorItem.isCollapsed {
            inspectorVisible.wrappedValue = !inspectorItem.isCollapsed
        }
        guard !applyingPosition, !dividerKey.isEmpty, !inspectorItem.isCollapsed, splitView.bounds.width > 0 else { return }
        UserDefaults.standard.set(Double(treeHost.view.frame.width / splitView.bounds.width), forKey: Self.storageKey(dividerKey))
    }
}
