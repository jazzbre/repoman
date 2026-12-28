import AppKit

extension NSColor {
    convenience init(packedRGB value: Int) {
        self.init(srgbRed: CGFloat(value & 255) / 255, green: CGFloat((value >> 8) & 255) / 255,
            blue: CGFloat((value >> 16) & 255) / 255, alpha: 1)
    }
}

struct DesktopPalette {
    let colors: [String: NSColor]
    let conflictBands: [NSColor]
    let conflictBar: NSColor
    let conflictInk: NSColor
    let conflictMark: NSColor
    let head: NSColor
    let words: [NSColor]
    let graph: [NSColor]
    let chips: [[String: NSColor]]

    init(_ message: Payload) {
        colors = (message[2] as! [String: Int]).mapValues(NSColor.init(packedRGB:))
        let conflict = message[7] as! [String: Any]
        conflictBands = (conflict["bands"] as! [Int]).map(NSColor.init(packedRGB:))
        conflictBar = NSColor(packedRGB: conflict["bar"] as! Int)
        conflictInk = NSColor(packedRGB: conflict["bar_ink"] as! Int)
        conflictMark = NSColor(packedRGB: conflict["mark"] as! Int)
        head = NSColor(packedRGB: message.integer(3))
        words = (message[4] as! [Int]).map(NSColor.init(packedRGB:))
        graph = (message[5] as! [Int]).map(NSColor.init(packedRGB:))
        chips = (message[6] as! [[String: Int]]).map { $0.mapValues(NSColor.init(packedRGB:)) }
    }
    subscript(_ name: String) -> NSColor { colors[name]! }
}

extension DesktopWindow {
    func applyColors(_ colors: DesktopPalette) {
        palette = colors
        window.backgroundColor = colors["chrome"]
        window.titlebarAppearsTransparent = true
        root.needsDisplay = true
        tabs.needsDisplay = true
        conflictOverview.needsDisplay = true
        for (id, view) in views {
            view.needsDisplay = true
            if let button = view as? CommandButton {
                button.contentTintColor = colors["ink"]
            }
            guard let field = view as? NSTextField else { continue }
            field.textColor = colors[invalidSearches.contains(id) ? "removed_ink" : [WORKSPACE_LABEL, LOCATION, OLD_LABEL, NEW_LABEL].contains(id) ? "muted" : "ink"]
            if field.isEditable {
                field.isBezeled = false
                field.drawsBackground = true
                field.backgroundColor = colors["field"]
                if let placeholder = field.placeholderString {
                    field.placeholderAttributedString = NSAttributedString(string: placeholder, attributes: [.foregroundColor: colors["disabled"]])
                }
                if let editor = field.currentEditor() as? NSTextView {
                    applyEditorColors(editor, background: "field")
                }
            }
        }
        (views[CHIP] as? NSTextField)?.backgroundColor = colors["selected"]
        applyEditorColors(body, background: "field")
        applyEditorColors(summary, background: "inspect")
        for report in details.keys {
            if let editor = (report.contentView as? NSScrollView)?.documentView as? NSTextView {
                applyEditorColors(editor, background: "canvas")
            }
        }
        for table in tables.values { table.applyBackground() }
        for button in actionBar.arrangedSubviews { button.needsDisplay = true }
    }
    func applyFormColors(_ view: NSView) {
        guard let palette else { return }
        if let field = view as? NSTextField {
            field.textColor = palette["ink"]
            if field.isEditable {
                field.isBezeled = false
                field.drawsBackground = true
                field.backgroundColor = palette["field"]
            }
        }
        else if let scroll = view as? NSScrollView, let editor = scroll.documentView as? NSTextView {
            applyEditorColors(editor, background: editor.isEditable ? "field" : "canvas")
        }
        else if let stack = view as? NSStackView {
            for child in stack.arrangedSubviews { applyFormColors(child) }
        }
    }
    func applyEditorColors(_ editor: NSTextView, background: String) {
        guard let palette else { return }
        editor.backgroundColor = palette[background]
        editor.textColor = palette["ink"]
        editor.insertionPointColor = palette["ink"]
        editor.selectedTextAttributes = [.backgroundColor: palette["selected"], .foregroundColor: palette["ink"]]
    }
    func controlTextDidBeginEditing(_ notification: Notification) {
        if let field = notification.object as? NSTextField, let editor = field.currentEditor() as? NSTextView {
            applyEditorColors(editor, background: "field")
        }
    }
    func drawWorkspace() {
        guard let palette else { return }
        let width = root.bounds.width
        func fill(_ color: String, _ left: CGFloat, _ top: CGFloat, _ right: CGFloat, _ bottom: CGFloat) {
            palette[color].setFill()
            NSRect(x: left, y: top, width: right - left, height: bottom - top).fill()
        }
        fill("chrome", 0, 0, width, root.bounds.height)
        fill("panel", 0, contentTop, width, contentBottom)
        if let title = views[TITLE], !title.isHidden {
            fill("panel", title.frame.minX, 2, title.frame.maxX, 44)
        }
        for y in [46, contentTop - 2, contentBottom] { fill("edge", 0, y, width, y + 1) }
        if history {
            fill("inspect", sideWidth + 1, previewTop + 23, width, contentBottom)
        }
        for id in [SEQUENCE_LABEL, BISECT_LABEL] {
            if let label = views[id], !label.isHidden {
                fill("inactive_selection", mainLeft, label.frame.minY - 4, history ? width : views[CHANGES]!.frame.maxX, label.frame.maxY + 4)
            }
        }
    }
}

private func caption(_ title: String, in rect: NSRect, font: NSFont, ink: NSColor, left: Bool = false) {
    let style = NSMutableParagraphStyle()
    style.alignment = left ? .left : .center
    style.lineBreakMode = .byTruncatingTail
    let height = ceil(font.ascender - font.descender + font.leading)
    let area = NSRect(x: rect.minX + 2, y: floor(rect.midY - height / 2), width: max(1, rect.width - 4), height: height)
    (title as NSString).draw(in: area, withAttributes: [.font: font, .foregroundColor: ink, .paragraphStyle: style])
}

final class WorkspaceSelector: NSPopUpButton {
    override func draw(_ dirtyRect: NSRect) {
        guard let colors = (window?.delegate as? DesktopWindow)?.palette else { return super.draw(dirtyRect) }
        colors[isHighlighted ? "selected" : "panel"].setFill()
        bounds.fill()
        let ink = colors[isEnabled ? "ink" : "disabled"]
        caption(titleOfSelectedItem ?? "", in: bounds.insetBy(dx: 4, dy: 0).divided(atDistance: 19, from: .maxXEdge).remainder,
            font: font ?? .systemFont(ofSize: 13), ink: ink, left: true)
        caption("⌄", in: bounds.divided(atDistance: 21, from: .maxXEdge).slice, font: .systemFont(ofSize: 15), ink: ink)
    }
}

final class RepositorySegments: NSSegmentedCell {
    override func drawSegment(_ segment: Int, inFrame frame: NSRect, with controlView: NSView) {
        guard let colors = (controlView.window?.delegate as? DesktopWindow)?.palette else {
            return super.drawSegment(segment, inFrame: frame, with: controlView)
        }
        let selected = isSelected(forSegment: segment)
        colors[selected ? "panel" : "chrome"].setFill()
        frame.fill()
        colors["edge"].setFill()
        NSRect(x: frame.maxX - 1, y: frame.minY, width: 1, height: frame.height).fill()
        if selected {
            colors["accent"].setFill()
            NSRect(x: frame.minX, y: frame.maxY - 2, width: frame.width, height: 2).fill()
        }
        caption(label(forSegment: segment) ?? "", in: frame, font: font ?? .systemFont(ofSize: 13), ink: colors[selected ? "ink" : "muted"])
    }
}

final class CommandButton: NSButton {
    override func rightMouseDown(with event: NSEvent) {
        if isEnabled { send(["context", tag, 0]) }
    }
    override func draw(_ dirtyRect: NSRect) {
        guard let colors = (window?.delegate as? DesktopWindow)?.palette else { return super.draw(dirtyRect) }
        let page = [LOCAL_PAGE, HISTORY_PAGE_BUTTON, REFLOG_PAGE].contains(tag)
        let tab = [TAB_COMMIT, TAB_CHANGES, TAB_TREE].contains(tag)
        let checkbox = [AMEND, PUSH_AFTER_COMMIT].contains(tag)
        let active = state == .on || isHighlighted
        let ink = colors[!isEnabled ? "disabled" : tab && active ? "accent" : "ink"]
        let face = font ?? .systemFont(ofSize: 13)
        if imagePosition == .imageAbove {
            colors[isHighlighted ? "edge" : "chrome"].setFill()
            bounds.fill()
            super.draw(dirtyRect)
            return
        }
        var background = !isEnabled ? "inspect" : active ? "selected" : "button"
        if page { background = active ? "inactive_selection" : "panel" }
        if tab || checkbox || tag == SIDEBAR_TITLE { background = "panel" }
        if tag == STATUS { background = "chrome" }
        colors[background].setFill()
        bounds.fill()
        var area = bounds
        if checkbox || page {
            let symbol = checkbox ? (state == .on ? "checkmark.square" : "square") :
                tag == LOCAL_PAGE ? "pencil" : tag == REFLOG_PAGE ? "clock.arrow.circlepath" : "list.bullet"
            let icon = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
            let box = NSRect(x: page ? 9 : 2, y: bounds.midY - 8, width: 16, height: 16)
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current?.cgContext.beginTransparencyLayer(auxiliaryInfo: nil)
            icon?.draw(in: box)
            colors[!isEnabled ? "disabled" : active ? "accent" : "muted"].setFill()
            box.fill(using: .sourceAtop)
            NSGraphicsContext.current?.cgContext.endTransparencyLayer()
            NSGraphicsContext.restoreGraphicsState()
            area = bounds.divided(atDistance: box.maxX + 5, from: .minXEdge).remainder
        }
        if tab && active {
            colors["accent"].setFill()
            NSRect(x: 0, y: bounds.maxY - 2, width: bounds.width, height: 2).fill()
        }
        caption(title, in: area, font: face, ink: ink, left: page || checkbox || alignment == .left)
    }
}
