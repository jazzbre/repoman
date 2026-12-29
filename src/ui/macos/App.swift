import AppKit

typealias Payload = [Any]
extension Array where Element == Any {
    func string(_ index: Int) -> String { indices.contains(index) ? self[index] as? String ?? "" : "" }
    func integer(_ index: Int) -> Int { indices.contains(index) ? self[index] as? Int ?? 0 : 0 }
    func flag(_ index: Int) -> Bool { indices.contains(index) && self[index] as? Bool == true }
    func array(_ index: Int) -> Payload { indices.contains(index) ? self[index] as? Payload ?? [] : [] }
}

func send(_ event: Payload) {
    guard let data = try? JSONSerialization.data(withJSONObject: event) else { return }
    String(decoding: data, as: UTF8.self).withCString { repoman_event($0) }
}

private var desktop: DesktopWindow!
@_cdecl("repoman_run") public func runApp() {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    desktop = DesktopWindow()
    app.delegate = desktop
    #if UI_TEST
        startSmokeTest(desktop)
    #endif
    app.run()
}

@_cdecl("repoman_release") public func releaseResponse(_ pointer: UnsafeMutablePointer<CChar>) { free(pointer) }

@_cdecl("repoman_request") public func request(_ pointer: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar> {
    autoreleasepool {
        let input = Data(bytes: pointer, count: strlen(pointer))
        let message = try! JSONSerialization.jsonObject(with: input) as! Payload
        let result = process(message) ?? NSNull()
        let data = try! JSONSerialization.data(withJSONObject: result, options: .fragmentsAllowed)
        return strdup(String(decoding: data, as: UTF8.self))!
    }
}

private func process(_ message: Payload) -> Any? {
    switch message.string(0) {
    case "confirmHost":
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        app.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "Trust SSH Host?"
        alert.informativeText = message.string(1)
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Trust Host")
        #if UI_TEST
            testHostConfirmation(alert)
        #endif
        return alert.runModal() == .alertSecondButtonReturn
    case "unlock", "keys", "forget": return keychain(message)
    case "trash":
        do {
            for path in message[1] as! [String] {
                try FileManager.default.trashItem(at: URL(fileURLWithPath: path), resultingItemURL: nil)
            }
        } catch { return error.localizedDescription }
        return nil
    case "table":
        let rows = message[2] as! [Payload]
        let selection = message[3] as! [Int]
        let id = message.integer(1)
        DispatchQueue.main.sync { desktop.tables[id]?.replace(rows, selection) }
        return nil
    case "dialog", "panel", "details":
        // Only the Rust dialog worker waits. AppKit continues handling other windows.
        let finished = DispatchSemaphore(value: 0)
        var answer: Any?
        DispatchQueue.main.async {
            desktop.present(message) { value in
                answer = value
                finished.signal()
            }
        }
        finished.wait()
        return answer
    default:
        return DispatchQueue.main.sync { desktop.handle(message) }
    }
}

@_cdecl("repoman_picture") public func picture(
    _ side: Int32, _ width: Int32, _ height: Int32, _ bytes: UnsafePointer<UInt8>
) {
    let size = NSSize(width: Int(width), height: Int(height))
    var image: NSImage?
    if width > 0 && height > 0,
        let provider = CGDataProvider(data: Data(bytes: bytes, count: Int(width * height * 4)) as CFData),
        let bitmap = CGImage(
            width: Int(width), height: Int(height), bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: Int(width * 4),
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: provider, decode: nil,
            shouldInterpolate: true, intent: .defaultIntent)
    {
        image = NSImage(cgImage: bitmap, size: size)
    }
    DispatchQueue.main.sync {
        desktop.images[Int(side)].image = image
        desktop.showPictures = true
        desktop.arrange()
    }
}

final class WorkspaceView: NSView {
    override var isFlipped: Bool { true }
    override func draw(_ dirtyRect: NSRect) { desktop?.drawWorkspace() }
    var acceptsFolders = false
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        acceptsFolders ? .copy : []
    }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        guard acceptsFolders,
            let urls = sender.draggingPasteboard.readObjects(
                forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty
        else { return false }
        if urls.count == 1 && ["patch", "diff"].contains(urls[0].pathExtension.lowercased()) {
            send(["patch", urls[0].path])
        }
        else {
            send(["folders", urls.map(\.path)])
        }
        return true
    }
}
final class Divider: NSView {
    override func resetCursorRects() {
        addCursorRect(bounds, cursor: bounds.width < bounds.height ? .resizeLeftRight : .resizeUpDown)
    }
    override func mouseDragged(with event: NSEvent) {
        let location = desktop.root.convert(event.locationInWindow, from: nil)
        desktop.moveDivider(Int(identifier!.rawValue)!, location)
    }
    override func mouseUp(with event: NSEvent) { send(["layout"]) }
    override func draw(_ dirtyRect: NSRect) {
        desktop?.palette?["edge"].setFill()
        bounds.insetBy(dx: bounds.width < bounds.height ? 2 : 0, dy: bounds.width < bounds.height ? 0 : 2).fill()
    }
}
final class DesktopWindow: NSObject, NSApplicationDelegate, NSWindowDelegate, NSTextFieldDelegate, NSTextViewDelegate {
    let root = WorkspaceView()
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1220, height: 790),
        styleMask: [.titled, .resizable, .closable, .miniaturizable], backing: .buffered, defer: false)
    var views = [Int: NSView]()
    var tables = [Int: RepositoryTable]()
    var menuItems = [Int: NSMenuItem]()
    var currentMenu: NSMenu?
    var disabled = Set<Int>()
    var hidden = Set<Int>()
    var labels = [Int: [String]]()
    var active = [Int: Int]()
    var activity = [Int: [Bool]]()
    var modified = [Bool]()
    var palette: DesktopPalette?
    var invalidSearches = Set<Int>()
    let workspace = WorkspaceSelector()
    let tabs = NSSegmentedControl()
    let tabScroll = NSScrollView()
    let body = NSTextView()
    let summary = NSTextView()
    let images = [NSImageView(), NSImageView()]
    let spinner = NSProgressIndicator()
    var selectedDiff = DIFF
    let conflictOverview = ConflictOverview()
    var currentConflictRow: Int?
    var lastConflictRow = 0
    var diffGeneration = 0
    var hoveredChange: (control: Int, row: Int)?
    var lineActions = Payload()
    let actionBar = NSStackView()
    var showPictures = false
    var git = false, history = false, hasRepository = false, more = false, bisect = false, split = false,
        conflict = false, canSplit = false
    var inspector = TAB_COMMIT
    var sequence = false, canSkip = false
    var toolbarCommands = [Int]()
    var bisectFinished = false
    var sideWidth: CGFloat = 256, filesRatio: CGFloat = 0.43, historyRatio: CGFloat = 0.49, changesRatio: CGFloat = 0.5
    var interfaceFont = NSFont.systemFont(ofSize: 13)
    var diffFont = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
    var suspendLayout = 0
    var closing = false
    var details: [NSWindow: () -> Void] = [:]
    var pendingFolders = [String]()
    var splash: NSPanel?
    var localMonitor: Any?
    var queuedDialogs = [() -> Void]()
    var showingDialog = false
    var updating = false

    override init() {
        super.init()
        window.title = "repoman"
        window.contentView = root
        window.contentMinSize = NSSize(width: 930, height: 620)
        window.center()
        window.delegate = self
        window.isReleasedWhenClosed = false
        root.registerForDraggedTypes([.fileURL])
        configureMenus()
        createControls()
        localMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self] event in
            if event.type == .keyDown { return self?.key(event) == true ? nil : event }
            self?.dismissSplash()
            return event
        }
        arrange()
    }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if closing { return .terminateNow }
        send(["close"])
        return .terminateCancel
    }
    func application(_ sender: NSApplication, openFiles filenames: [String]) {
        if root.acceptsFolders { send(["folders", filenames]) } else { pendingFolders += filenames }
        sender.reply(toOpenOrPrint: .success)
    }
    func applicationDidBecomeActive(_ notification: Notification) { if window.isVisible { send(["return"]) } }
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        window.makeKeyAndOrderFront(nil)
        return true
    }
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if sender == window {
            send(["close"])
            return false
        }
        return true
    }
    func windowWillClose(_ notification: Notification) {
        if let closingWindow = notification.object as? NSWindow { details.removeValue(forKey: closingWindow)?() }
    }
    func windowDidResize(_ notification: Notification) {
        arrange()
        centerSplash()
    }
    func windowDidEndLiveResize(_ notification: Notification) { send(["layout"]) }
    func windowDidMove(_ notification: Notification) { if window.isVisible { send(["layout"]) } }
    func controlTextDidChange(_ notification: Notification) {
        if !updating, let field = notification.object as? NSTextField { send(["command", field.tag]) }
    }
    func controlTextDidEndEditing(_ notification: Notification) {
        if let field = notification.object as? NSSearchField { send(["remember", field.tag]) }
    }
    func textDidChange(_ notification: Notification) { if !updating { send(["command", DESCRIPTION]) } }
    @objc func performCommand(_ sender: AnyObject) {
        let id = sender is NSMenuItem ? (sender as! NSMenuItem).tag : (sender as! NSControl).tag
        guard !disabled.contains(id) else { return }
        if id == WORKSPACE { active[id] = workspace.indexOfSelectedItem }
        if id == REPOSITORIES { active[id] = tabs.selectedSegment }
        if id == SIDEBAR_TITLE {
            send(["context", id, 0])
            return
        }
        send(["command", id])
    }
    func add(_ id: Int, _ view: NSView) {
        views[id] = view
        root.addSubview(view)
        if let control = view as? NSControl { control.tag = id }
    }
    func createControls() {
        workspace.target = self
        workspace.action = #selector(performCommand)
        add(WORKSPACE, workspace)
        tabs.cell = RepositorySegments()
        tabs.target = self
        tabs.action = #selector(performCommand)
        tabs.segmentStyle = .separated
        tabs.tag = REPOSITORIES
        tabScroll.documentView = tabs
        tabScroll.drawsBackground = false
        tabScroll.hasHorizontalScroller = true
        tabScroll.autohidesScrollers = true
        add(REPOSITORIES, tabScroll)
        for (id, title) in [
            (ADD_REPO, "Open repo"), (REFRESH, "Refresh"), (FETCH, "Fetch"), (PULL, "Pull"), (PUSH, "Push"),
            (UPDATE, "Update"), (NEW_BRANCH, "Branch"), (STASH, "Stash"), (LOCAL_PAGE, "Local Changes"),
            (HISTORY_PAGE_BUTTON, "All Commits"), (REFLOG_PAGE, "Reflog"), (PREPARE, "Stage"), (UNSTAGE, "Unstage"),
            (COMMIT, "Commit"), (STATUS, "Starting…"),
            (SIDEBAR_TITLE, "Repositories"), (DIFF_MODE, "Split"), (FILE_LIST_MENU, "•••"), (HISTORY_MENU, "•••"),
            (JUMP_TO_HEAD, "Jump to HEAD"), (LOAD_MORE, "Load More"), (TAB_COMMIT, "Commit"), (TAB_CHANGES, "Changes"),
            (TAB_TREE, "File Tree"), (CONTINUE_SEQUENCE, "Continue"), (SKIP_SEQUENCE, "Skip"),
            (ABORT_SEQUENCE, "Abort"), (DISCARD_AND_ABORT, "Discard & Abort"), (CONFLICT_PREVIOUS, "‹"),
            (CONFLICT_NEXT, "›"), (LFS_CONTENT, ""), (BISECT_GOOD, "Good"), (BISECT_BAD, "Bad"), (BISECT_SKIP, "Skip"),
            (BISECT_RESET, "Reset"), (FILTER_REGEX, ".*"), (REFERENCE_REGEX, ".*"), (HISTORY_REGEX, ".*"),
            (RECENT_REFERENCES, "⌄"), (RECENT_FILES, "⌄"), (RECENT_HISTORY, "⌄"),
        ] {
            let button = CommandButton(title: title, target: self, action: #selector(performCommand))
            button.bezelStyle = .rounded
            if let symbol = [ADD_REPO:"folder", REFRESH:"arrow.clockwise", FETCH:"icloud.and.arrow.down",
                PULL:"arrow.down", PUSH:"arrow.up", UPDATE:"arrow.down.circle", NEW_BRANCH:"plus", STASH:"archivebox"][id] {
                button.isBordered = false
                button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: title)
                button.imagePosition = .imageAbove
                button.toolTip = title
            }
            if [STATUS, SIDEBAR_TITLE].contains(id) {
                button.isBordered = false
                button.alignment = .left
            }
            button.cell?.lineBreakMode = .byTruncatingTail
            if [
                FILTER_REGEX, REFERENCE_REGEX, HISTORY_REGEX, LOCAL_PAGE, HISTORY_PAGE_BUTTON, REFLOG_PAGE, TAB_TREE, TAB_CHANGES,
                TAB_COMMIT,
            ].contains(id) {
                button.setButtonType(.pushOnPushOff)
            }
            add(id, button)
        }
        for (id, title) in [(AMEND, "Amend"), (PUSH_AFTER_COMMIT, "Push after commit")] {
            let checkbox = CommandButton(title: title, target: self, action: #selector(performCommand))
            checkbox.setButtonType(.switch)
            add(id, checkbox)
        }
        for id in [
            TITLE, LOCATION, CHANGES_LABEL, STAGED_LABEL, DIFF_LABEL, HISTORY_TITLE, BISECT_LABEL, SEQUENCE_LABEL,
            CONFLICT_POSITION, OLD_LABEL, NEW_LABEL, WORKSPACE_LABEL, BRANCH_LABEL, FILES_HEADER, REVISION_TITLE, CHIP,
        ] {
            let field = NSTextField(labelWithString: "")
            field.lineBreakMode = .byTruncatingMiddle
            field.font = .systemFont(ofSize: 12, weight: .semibold)
            if [TITLE, LOCATION, CHIP].contains(id) { field.alignment = .center }
            if id == CHIP {
                field.wantsLayer = true
                field.layer?.cornerRadius = 21
                field.drawsBackground = true
            }
            add(id, field)
        }
        setText(WORKSPACE_LABEL, "Workspace")
        setText(BRANCH_LABEL, "References")
        for (id, hint) in [
            (MESSAGE, "Commit summary"), (REF_FILTER, "Filter references"), (FILE_FILTER, "Filter files"),
            (HISTORY_SEARCH, "Search history"),
        ] {
            let field: NSTextField = id == MESSAGE ? NSTextField() : NSSearchField()
            field.placeholderString = hint
            field.delegate = self
            add(id, field)
        }
        for (id, editor) in [(DESCRIPTION, body), (REVISION_SUMMARY, summary)] {
            let scroll = NSScrollView()
            scroll.hasVerticalScroller = true
            scroll.borderType = .noBorder
            editor.isRichText = false
            editor.isEditable = id == DESCRIPTION
            editor.textContainerInset = NSSize(width: 6, height: 6)
            editor.isAutomaticQuoteSubstitutionEnabled = false
            editor.isAutomaticDashSubstitutionEnabled = false
            editor.autoresizingMask = [.width]
            editor.textContainer?.widthTracksTextView = true
            if id == DESCRIPTION { editor.delegate = self }
            scroll.documentView = editor
            add(id, scroll)
        }
        for id in [CHANGES, STAGED, REFS, HISTORY_LIST, REVISION_FILES, DIFF, SPLIT_OLD, SPLIT_NEW] {
            let table = RepositoryTable(id, self)
            tables[id] = table
            add(id, table.scroller)
        }
        for id in [SIDEBAR_DIVIDER, FILES_DIVIDER, INSPECTOR_DIVIDER, STAGING_DIVIDER] {
            let divider = Divider()
            divider.identifier = NSUserInterfaceItemIdentifier(String(id))
            add(id, divider)
        }
        root.addSubview(conflictOverview)
        actionBar.spacing = 3
        root.addSubview(actionBar)
        for image in images {
            image.imageScaling = .scaleProportionallyDown
            root.addSubview(image)
        }
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        root.addSubview(spinner)
    }
}

extension DesktopWindow {
    func showSplash(_ version: String) {
        var length = 0
        let bytes = repoman_splash(&length)
        guard let artwork = NSImage(data: Data(bytes: bytes, count: length)), let palette else { return }
        let bounds = NSRect(x: 0, y: 0, width: 640, height: 400)
        let panel = NSPanel(contentRect: bounds, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.ignoresMouseEvents = true
        panel.isFloatingPanel = false
        panel.isReleasedWhenClosed = false
        let image = NSImageView(frame: bounds)
        image.image = artwork
        image.imageScaling = .scaleAxesIndependently
        panel.contentView = image
        let label = NSTextField(labelWithString: version)
        label.font = .monospacedSystemFont(ofSize: 16, weight: .regular)
        label.textColor = palette["ink"]
        label.shadow = NSShadow()
        label.shadow?.shadowColor = palette["chrome"]
        label.shadow?.shadowOffset = NSSize(width: 1, height: -1)
        label.sizeToFit()
        label.setFrameOrigin(NSPoint(x: bounds.width - label.frame.width - 12, y: 10))
        image.addSubview(label)
        splash = panel
        centerSplash()
        window.addChildWindow(panel, ordered: .above)
        DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak self] in self?.dismissSplash() }
    }
    func centerSplash() {
        guard let splash else { return }
        splash.setFrameOrigin(NSPoint(x: window.frame.midX - splash.frame.width / 2, y: window.frame.midY - splash.frame.height / 2))
    }
    func dismissSplash() {
        guard let splash else { return }
        window.removeChildWindow(splash)
        splash.orderOut(nil)
        self.splash = nil
    }
}
