import AppKit

extension DesktopWindow {
    func present(_ message: Payload, completion: @escaping (Any?) -> Void) {
        if message.string(0) == "details" {
            let report = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 780, height: 540), styleMask: [.closable, .titled, .resizable],
                backing: .buffered, defer: false)
            report.title = message.string(1)
            report.delegate = self
            report.isReleasedWhenClosed = false
            let scroll = NSTextView.scrollableTextView()
            let text = scroll.documentView as! NSTextView
            text.isEditable = false
            text.font = diffFont
            text.textContainerInset = NSSize(width: 12, height: 12)
            text.string = message.string(2).replacingOccurrences(of: "\r\n", with: "\n")
            applyEditorColors(text, background: "canvas")
            report.contentView = scroll
            report.center()
            details[report] = { completion([]) }
            report.makeKeyAndOrderFront(nil)
            return
        }
        if showingDialog {
            queuedDialogs.append { self.present(message, completion: completion) }
            return
        }
        showingDialog = true
        func finish(_ value: Any?) {
            completion(value)
            self.showingDialog = false
            if !self.queuedDialogs.isEmpty { self.queuedDialogs.removeFirst()() }
        }
        if message.string(0) == "panel" {
            let panel: NSSavePanel
            if message.string(1) == "save" {
                panel = NSSavePanel()
                panel.nameFieldStringValue = message.string(2)
            }
            else {
                let open = NSOpenPanel()
                open.canChooseDirectories = message.string(1) == "folder"
                open.canChooseFiles = !open.canChooseDirectories
                open.resolvesAliases = true
                panel = open
            }
            panel.beginSheetModal(for: window) { response in finish(response == .OK ? panel.url?.path : nil) }
        }
        else {
            let sheet = FormSheet(message)
            applyFormColors(sheet.stack)
            sheet.present(window, finish)
        }
    }
}

final class RebaseAction: NSPopUpButton {
    var shortcuts = [String]()
    var moveRow: ((Int) -> Void)?
    override var acceptsFirstResponder: Bool { true }
    override func keyDown(with event: NSEvent) {
        let modifiers = event.modifierFlags.intersection([.command, .control, .option])
        if modifiers == .option && [125, 126].contains(event.keyCode) {
            moveRow?(event.keyCode == 125 ? 1 : -1)
        }
        else if modifiers.isEmpty, let key = event.charactersIgnoringModifiers?.lowercased(),
            let index = shortcuts.firstIndex(of: key) {
            selectItem(at: index)
        }
        else {
            super.keyDown(with: event)
        }
    }
}

private final class RebaseLabel: NSTextField {
    var dragRow: ((NSPoint) -> Void)?
    weak var actionMenu: RebaseAction?
    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(actionMenu)
    }
    override func mouseDragged(with event: NSEvent) {
        autoscroll(with: event)
        dragRow?(event.locationInWindow)
    }
}

private final class FormSheet: NSObject, NSTextFieldDelegate {
    let alert = NSAlert()
    let fields: [Payload]
    var inputs = [NSView]()
    var values = [() -> Any]()
    var suggestions = [Int: String]()
    let stack = NSStackView()
    let width: CGFloat = 475
    var todo = [(Int, NSPopUpButton, NSTextView, NSStackView)]()
    var todoStack = NSStackView()
    let destructive: Bool
    init(_ message: Payload) {
        fields = message[5] as! [Payload]
        destructive = message.flag(4)
        super.init()
        alert.messageText = message.string(1)
        alert.informativeText = [message.string(2), message.string(6)].filter { !$0.isEmpty }.joined(separator: "\n\n")
        let title = message.string(3).replacingOccurrences(of: "&", with: "")
        if destructive {
            alert.alertStyle = .warning
            alert.addButton(withTitle: "Cancel")
            alert.addButton(withTitle: title).hasDestructiveAction = true
        }
        else {
            alert.addButton(withTitle: title)
            alert.addButton(withTitle: "Cancel")
        }
        if fields.isEmpty { return }
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 7
        for (index, field) in fields.enumerated() { append(field, index) }
        updateDependents()
        let height = stack.fittingSize.height
        stack.frame = NSRect(x: 0, y: 0, width: width, height: height)
        if height > 385 {
            let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: width + 17, height: 385))
            scroll.hasVerticalScroller = true
            scroll.documentView = stack
            stack.scroll(NSPoint(x: 0, y: height - 385))
            alert.accessoryView = scroll
        }
        else {
            alert.accessoryView = stack
        }
        alert.window.initialFirstResponder = inputs.first(where: { $0 is NSTextField || $0 is NSTextView })
    }
    func present(_ window: NSWindow, _ completion: @escaping (Any?) -> Void) {
        if let action = todo.first?.1 { alert.window.initialFirstResponder = action }
        alert.beginSheetModal(for: window) { [self] result in
            let accepted = result == (destructive ? .alertSecondButtonReturn : .alertFirstButtonReturn)
            completion(accepted ? values.map { $0() } : nil)
        }
    }
    func add(_ view: NSView, _ height: CGFloat? = nil) {
        stack.addArrangedSubview(view)
        view.widthAnchor.constraint(equalToConstant: width).isActive = true
        if let height { view.heightAnchor.constraint(equalToConstant: height).isActive = true }
    }
    func append(_ field: Payload, _ index: Int) {
        let kind = field.string(0)
        let label = field.string(1).replacingOccurrences(of: "&", with: "")
        let value = field.string(2)
        if !label.isEmpty && kind != "check" { add(NSTextField(labelWithString: label)) }
        switch kind {
        case "note":
            let note = NSTextField(wrappingLabelWithString: value)
            note.preferredMaxLayoutWidth = width
            note.textColor = .secondaryLabelColor
            add(note)
            inputs.append(note)
            values.append { value }
        case "choice", "font":
            let popup = NSPopUpButton()
            let options = kind == "font" ? NSFontManager.shared.availableFonts.sorted() : field[3] as! [String]
            popup.addItems(withTitles: options)
            popup.selectItem(withTitle: value)
            popup.target = self
            popup.action = #selector(updateDependents)
            add(popup)
            inputs.append(popup)
            values.append { popup.titleOfSelectedItem ?? "" }
        case "check":
            let check = NSButton(checkboxWithTitle: label, target: self, action: #selector(updateDependents))
            check.state = field.flag(2) ? .on : .off
            add(check)
            inputs.append(check)
            values.append { check.state == .on }
        case "list":
            var buttons = [NSButton]()
            for item in field[2] as! [Payload] {
                let check = NSButton(checkboxWithTitle: item.string(0), target: nil, action: nil)
                check.state = item.flag(1) ? .on : .off
                add(check)
                buttons.append(check)
            }
            inputs.append(stack)
            values.append { buttons.map { $0.state == .on } }
        case "todo":
            todoStack.orientation = .vertical
            todoStack.alignment = .leading
            for (row, item) in (field[2] as! [Payload]).enumerated() {
                let action = RebaseAction()
                action.shortcuts = field[4] as! [String]
                action.moveRow = { [weak self] direction in self?.moveCommit(row, by: direction) }
                action.addItems(withTitles: field[3] as! [String])
                action.selectItem(withTitle: item.string(1))
                let name = RebaseLabel(labelWithString: item.string(0))
                name.actionMenu = action
                name.toolTip = "Drag to reorder, or use Option + Up/Down. Choose an action with P, R, E, S, F or D."
                name.dragRow = { [weak self] point in
                    guard let self, let index = self.todo.firstIndex(where: { $0.0 == row }),
                        let target = self.todo.firstIndex(where: { $0.3.bounds.contains($0.3.convert(point, from: nil)) })
                    else { return }
                    self.moveCommit(row, by: target - index)
                }
                name.lineBreakMode = .byTruncatingTail
                let up = NSButton(title: "↑", target: self, action: #selector(move))
                up.tag = row + 1
                let down = NSButton(title: "↓", target: self, action: #selector(move))
                down.tag = -row - 1
                let line = NSStackView(views: [action, name, up, down])
                let scroll = NSTextView.scrollableTextView()
                let editor = scroll.documentView as! NSTextView
                editor.isRichText = false
                editor.string = item.string(2)
                scroll.heightAnchor.constraint(equalToConstant: 54).isActive = true
                let group = NSStackView(views: [line, scroll])
                group.orientation = .vertical
                for view in [line, scroll] { view.widthAnchor.constraint(equalToConstant: width).isActive = true }
                todoStack.addArrangedSubview(group)
                todo.append((row, action, editor, group))
            }
            add(todoStack)
            inputs.append(todoStack)
            values.append { [unowned self] in
                self.todo.map { entry -> Payload in [entry.0, entry.1.titleOfSelectedItem ?? "", entry.2.string] }
            }
        default:
            if kind == "value" || kind == "keys" || field.integer(3) > 1 {
                let scroll = NSTextView.scrollableTextView()
                let editor = scroll.documentView as! NSTextView
                editor.isRichText = false
                editor.isEditable = kind != "value"
                editor.string = value.replacingOccurrences(of: "\r\n", with: "\n")
                editor.isAutomaticQuoteSubstitutionEnabled = false
                editor.isAutomaticDashSubstitutionEnabled = false
                add(scroll, kind == "value" ? 128 : CGFloat(max(3, field.integer(3))) * 18)
                inputs.append(editor)
                values.append { editor.string }
            }
            else {
                let text = NSTextField(string: value)
                text.delegate = self
                add(text, 24)
                inputs.append(text)
                values.append { text.stringValue }
            }
            if kind == "folder" || kind == "keys" {
                let browse = NSButton(title: "Browse…", target: self, action: #selector(browse))
                browse.tag = index
                stack.addArrangedSubview(browse)
            }
        }
    }
    @objc func browse(_ sender: NSButton) {
        let panel = NSOpenPanel()
        let keys = fields[sender.tag].string(0) == "keys"
        panel.canChooseDirectories = !keys
        panel.canChooseFiles = keys
        panel.allowsMultipleSelection = keys
        panel.showsHiddenFiles = true
        panel.beginSheetModal(for: alert.window) { [self] response in
            guard response == .OK else { return }
            if let editor = inputs[sender.tag] as? NSTextView {
                editor.string = ([editor.string] + panel.urls.map(\.path)).filter { !$0.isEmpty }.joined(
                    separator: "\n")
            }
            else {
                (inputs[sender.tag] as? NSTextField)?.stringValue = panel.url?.path ?? ""
            }
        }
    }
    @objc func move(_ sender: NSButton) {
        moveCommit(abs(sender.tag) - 1, by: sender.tag > 0 ? -1 : 1)
    }
    func moveCommit(_ row: Int, by direction: Int) {
        guard direction != 0, let index = todo.firstIndex(where: { $0.0 == row }) else { return }
        let destination = index + direction
        guard todo.indices.contains(destination) else { return }
        let entry = todo.remove(at: index)
        todo.insert(entry, at: destination)
        entry.3.removeFromSuperview()
        todoStack.insertArrangedSubview(entry.3, at: destination)
        todoStack.layoutSubtreeIfNeeded()
        alert.window.makeFirstResponder(entry.1)
        entry.3.scrollToVisible(entry.3.bounds)
    }
    func controlTextDidChange(_ notification: Notification) { updateDependents() }
    @objc func updateDependents() {
        if alert.messageText == "Add from URL", fields.count == 6 {
            let git = values[0]() as? String == "Git"
            (inputs[4] as? NSControl)?.isEnabled = git
            (inputs[5] as? NSControl)?.isEnabled = !git
        }
        for (index, field) in fields.enumerated() {
            if field.string(0) == "check", field.count > 3, let parent = field[3] as? Int {
                (inputs[index] as? NSButton)?.isEnabled = values[parent]() as? Bool == true
            }
            guard field.count > 5, let source = field[5] as? Int, let text = values[source]() as? String else {
                continue
            }
            if let popup = inputs[index] as? NSPopUpButton {
                let previous = popup.titleOfSelectedItem ?? field.string(2)
                let choices = (field[3] as! [String]).filter { $0.hasPrefix(text + "/") }
                popup.removeAllItems()
                popup.addItems(withTitles: choices)
                if let slash = previous.firstIndex(of: "/") { popup.selectItem(withTitle: text + previous[slash...]) }
            }
            else if let input = inputs[index] as? NSTextField {
                let name = suggestedFolder(text, alert.messageText)
                if input.stringValue.isEmpty || input.stringValue == suggestions[index] { input.stringValue = name }
                suggestions[index] = name
            }
        }
    }
}

func suggestedFolder(_ source: String, _ title: String) -> String {
    source.withCString {
        let result = repoman_suggest($0, title.lowercased().contains("worktree"))
        defer { repoman_release_suggestion(result) }
        return String(cString: result)
    }
}
