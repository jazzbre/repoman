import AppKit

final class RepositoryTable: NSTableView, NSTableViewDelegate, NSTableViewDataSource {
    unowned let owner: DesktopWindow
    let scroller = NSScrollView()
    var rows = [Payload]()
    var updating = false
    var syncing = false
    var isDiff: Bool { [DIFF, SPLIT_OLD, SPLIT_NEW].contains(tag) }
    var selected: [Int] { Array(selectedRowIndexes) }
    init(_ id: Int, _ owner: DesktopWindow) {
        self.owner = owner
        super.init(frame: .zero)
        tag = id
        headerView = nil
        allowsMultipleSelection = [CHANGES, STAGED, HISTORY_LIST, DIFF, SPLIT_OLD, SPLIT_NEW].contains(id)
        allowsColumnReordering = false
        intercellSpacing = .zero
        rowHeight = isDiff ? 19 : 25
        style = .plain
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(String(id)))
        column.minWidth = 1
        addTableColumn(column)
        columnAutoresizingStyle = isDiff ? .noColumnAutoresizing : .lastColumnOnlyAutoresizingStyle
        delegate = self
        dataSource = self
        target = self
        doubleAction = #selector(activate)
        scroller.hasVerticalScroller = true
        scroller.hasHorizontalScroller = isDiff
        scroller.autohidesScrollers = true
        scroller.documentView = self
        if isDiff {
            addTrackingArea(NSTrackingArea(rect: .zero, options: [.inVisibleRect, .mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow], owner: self))
            scroller.contentView.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(clearHover), name: NSView.boundsDidChangeNotification, object: scroller.contentView)
        }
        if id == SPLIT_OLD || id == SPLIT_NEW {
            scroller.contentView.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(
                self, selector: #selector(syncScroll), name: NSView.boundsDidChangeNotification,
                object: scroller.contentView)
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    @objc func clearHover() {
        if owner.hoveredChange?.control == tag {
            owner.hoveredChange = nil
            owner.updateLineActions()
        }
        else if owner.selectedDiff == tag {
            owner.positionLineActions()
        }
    }
    func hoverChange(at row: Int) {
        guard isEnabled, rows.indices.contains(row), rows[row].flag(5),
            !selectedRowIndexes.contains(row), !owner.history else {
            clearHover()
            return
        }
        if owner.hoveredChange?.control == tag && owner.hoveredChange?.row == row { return }
        owner.hoveredChange = (tag, row)
        owner.updateLineActions()
    }
    override func mouseMoved(with event: NSEvent) {
        guard isDiff else { return super.mouseMoved(with: event) }
        let location = owner.root.convert(event.locationInWindow, from: nil)
        if !owner.actionBar.isHidden && owner.actionBar.frame.contains(location) { return }
        hoverChange(at: row(at: convert(event.locationInWindow, from: nil)))
    }
    override func mouseExited(with event: NSEvent) {
        if isDiff { clearHover() }
        super.mouseExited(with: event)
    }
    @objc func syncScroll() {
        guard !syncing, let other = owner.tables[tag == SPLIT_OLD ? SPLIT_NEW : SPLIT_OLD] else { return }
        let clip = other.scroller.contentView
        let y = scroller.contentView.bounds.minY
        if clip.bounds.minY != y {
            other.syncing = true
            clip.scroll(to: NSPoint(x: clip.bounds.minX, y: y))
            other.scroller.reflectScrolledClipView(clip)
            other.syncing = false
        }
    }
    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }
    func tableView(_ tableView: NSTableView, objectValueFor column: NSTableColumn?, row: Int) -> Any? {
        rows.indices.contains(row) ? rows[row].string(0) : nil
    }
    func appendDiff(_ values: [Payload], start: Int, width: CGFloat) {
        if start == 0 {
            replace(values, [], width: width)
            scroll(NSPoint.zero)
        }
        else if rows.count == start {
            rows.append(contentsOf: values)
            tableColumns[0].width = max(tableColumns[0].width, width)
            noteNumberOfRowsChanged()
        }
    }
    func replace(_ values: [Payload], _ selection: [Int], width: CGFloat = 0) {
        updating = true
        rows = values
        if isDiff { tableColumns[0].width = max(300, width) }
        reloadData()
        selectRowIndexes(IndexSet(selection.filter { rows.indices.contains($0) }), byExtendingSelection: false)
        updating = false
    }
    func setSelection(_ selection: [Int]) {
        guard selected != selection else { return }
        updating = true
        selectRowIndexes(IndexSet(selection.filter { rows.indices.contains($0) }), byExtendingSelection: false)
        if let row = selection.first, rows.indices.contains(row) { scrollRowToVisible(row) }
        updating = false
    }
    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !updating, !owner.updating, isEnabled else { return }
        if isDiff {
            owner.hoveredChange = nil
            if selectedRow >= 0 {
                owner.selectedDiff = tag
                if tag != DIFF { owner.tables[tag == SPLIT_OLD ? SPLIT_NEW : SPLIT_OLD]?.setSelection([]) }
            }
            owner.updateLineActions()
            return
        }
        if tag == REFS {
            if selectedRow >= 0 && !rows[selectedRow].flag(3) { send(["command", REFS]) }
            return
        }
        if (tag == CHANGES || tag == STAGED) && selectedRow >= 0 {
            owner.tables[tag == CHANGES ? STAGED : CHANGES]?.setSelection([])
        }
        send(["select", tag])
    }
    @objc func activate() {
        guard isEnabled, selectedRow >= 0 else { return }
        if tag == REFS && rows[selectedRow].flag(4) { send(["shortcut", tag, "submodule"]) }
        if tag == REVISION_FILES { send(["command", FILE_OPEN]) }
        if tag == CHANGES || tag == STAGED { send(["shortcut", tag, tag == CHANGES ? "prepare" : "unstage"]) }
    }
    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        let row = row(at: convert(event.locationInWindow, from: nil))
        if rows.indices.contains(row), [REFS, CHANGES, STAGED].contains(tag), rows[row].flag(3) {
            send(["toggle", tag, row])
            return
        }
        super.mouseDown(with: event)
    }
    override func rightMouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        let row = row(at: convert(event.locationInWindow, from: nil))
        window?.makeFirstResponder(self)
        if isDiff && row < 0 { return }
        if !isDiff {
            if row >= 0 && !selectedRowIndexes.contains(row) { setSelection([row]) }
            if row < 0 { setSelection([]) }
            if tag == CHANGES || tag == STAGED { owner.tables[tag == CHANGES ? STAGED : CHANGES]?.setSelection([]) }
        }
        else if !selectedRowIndexes.contains(row) {
            setSelection([])
        }
        send(["context", tag, max(row, 0)])
    }
    override func keyDown(with event: NSEvent) {
        guard isEnabled else { return }
        if [36, 76, 123, 124].contains(event.keyCode), [REFS, CHANGES, STAGED].contains(tag), selectedRow >= 0,
            rows[selectedRow].flag(3)
        {
            if [36, 76].contains(event.keyCode) {
                send(["toggle", tag, selectedRow])
            }
            else {
                send(["toggle", tag, selectedRow, event.keyCode == 124])
            }
            return
        }
        if [36, 76].contains(event.keyCode), [CHANGES, STAGED, REVISION_FILES].contains(tag) {
            activate()
            return
        }
        if [51, 117].contains(event.keyCode), [CHANGES, STAGED].contains(tag) {
            send(["shortcut", tag, "delete"])
            return
        }
        super.keyDown(with: event)
    }
    func applyBackground() {
        guard let palette = owner.palette else { return }
        backgroundColor = palette[tag == REFS ? "panel" : tag == REVISION_FILES && owner.inspector == TAB_COMMIT ? "inspect" : "canvas"]
        scroller.backgroundColor = backgroundColor
        needsDisplay = true
    }
    override func drawRow(_ row: Int, clipRect: NSRect) {
        guard rows.indices.contains(row) else { return }
        let data = rows[row]
        let rect = rect(ofRow: row)
        let selected = selectedRowIndexes.contains(row)
        guard let colors = owner.palette else { return }
        let ink = colors["ink"]
        let secondary = selected ? ink : colors["muted"]
        if selected {
            colors[window?.firstResponder === self ? "selected" : "inactive_selection"].setFill()
        }
        else if tag == HISTORY_LIST && data.flag(8) { colors.head.setFill() }
        else { backgroundColor.setFill() }
        rect.fill()
        let font = isDiff ? owner.diffFont : owner.interfaceFont
        func draw(_ string: String, _ offset: CGFloat, _ width: CGFloat, _ color: NSColor, _ face: NSFont? = nil) {
            let style = NSMutableParagraphStyle()
            style.lineBreakMode = .byTruncatingTail
            let attributes: [NSAttributedString.Key: Any] = [
                .font: face ?? font, .foregroundColor: color, .paragraphStyle: style,
            ]
            let text = NSMutableAttributedString(string: string, attributes: attributes)
            if isDiff, !selected, string == data.string(0), data.integer(3) > 0, data.integer(2) + data.integer(3) <= text.length {
                text.addAttribute(
                    .backgroundColor,
                    value: colors.words[data.integer(1) == 1 ? 1 : 0],
                    range: NSRange(location: data.integer(2), length: data.integer(3)))
            }
            text.draw(
                in: NSRect(
                    x: offset, y: rect.minY + max(0, (rect.height - font.pointSize - 4) / 2), width: max(1, width),
                    height: rect.height))
        }
        if isDiff {
            let kind = data.integer(1)
            let numbers = data.array(4)
            let split = tag != DIFF
            if !selected && (1...4).contains(kind) && (split || (!numbers.isEmpty && kind < 3)) {
                colors[["canvas", "removed_line", "added_line", "inspect", "panel"][kind]].setFill()
                rect.fill()
            }
            if !selected && (5...7).contains(kind) {
                colors.conflictBands[kind - 5].setFill()
                rect.fill()
            }
            if kind == 8 {
                colors.conflictBar.setFill()
                if data.string(0).isEmpty {
                    NSRect(x: 0, y: rect.midY - 1, width: rect.width, height: 2).fill()
                }
                else {
                    rect.fill()
                    draw(data.string(0), 9, rect.width - 18, colors.conflictInk, .boldSystemFont(ofSize: font.pointSize))
                }
            }
            if owner.conflict, let start = owner.currentConflictRow, row >= start, row <= owner.lastConflictRow {
                colors["accent"].setFill()
                NSRect(x: 0, y: rect.minY, width: 4, height: rect.height).fill()
            }
            if kind == 8 { return }
            var offset: CGFloat = 8
            if !numbers.isEmpty {
                for (side, number) in numbers.enumerated() {
                    if let number = number as? Int { draw(String(number), 5 + CGFloat(side) * 50, 48, secondary) }
                }
                offset = 106
            }
            else if split || data[4] is Int {
                if let number = data[4] as? Int { draw(String(number), 5, 47, secondary) }
                colors["edge"].setFill()
                NSRect(x: 52, y: rect.minY, width: 1, height: rect.height).fill()
                offset = 58
            }
            var foreground = kind == 3 || kind == 6 ? secondary : ink
            if !split && !selected && (1...3).contains(kind) {
                foreground = colors[["ink", "removed_ink", "added_ink", "accent"][kind]]
            }
            draw(data.string(0), offset, rect.width - offset, foreground)
        }
        else if tag == HISTORY_LIST {
            let palette = colors.graph
            let lane = data.integer(5)
            let x = CGFloat(lane) * 12 + 11
            let point = NSPoint(x: x, y: rect.midY)
            var graphWidth = x + 12
            for edge in data[6] as? [[Int]] ?? [] {
                let line = NSBezierPath()
                line.move(to: NSPoint(x: CGFloat(edge[0]) * 12 + 11, y: edge[0] == lane ? rect.midY : rect.minY))
                line.line(to: NSPoint(x: CGFloat(edge[1]) * 12 + 11, y: rect.maxY))
                palette[edge[2] % palette.count].setStroke()
                line.lineWidth = 1.6
                line.stroke()
                graphWidth = max(graphWidth, CGFloat(max(edge[0], edge[1])) * 12 + 24)
            }
            palette[data.integer(7) % palette.count].setFill()
            if data.flag(9) { NSRect(x: x - 1, y: rect.minY, width: 2, height: rect.height / 2).fill() }
            let mark = data.string(10)
            let head = data.flag(8)
            let radius: CGFloat = !mark.isEmpty ? 5 : head ? 6 : 3
            if !mark.isEmpty { colors[mark].setFill() }
            else if head { colors["accent"].setFill() }
            NSBezierPath(ovalIn: NSRect(x: point.x - radius, y: point.y - radius, width: radius * 2, height: radius * 2)).fill()
            if head {
                (selected ? colors[window?.firstResponder === self ? "selected" : "inactive_selection"] : colors.head).setFill()
                NSBezierPath(ovalIn: NSRect(x: point.x - 3, y: point.y - 3, width: 6, height: 6)).fill()
            }
            var labelWidth: CGFloat = 0
            for reference in data[4] as? [Payload] ?? [] {
                let style = colors.chips[reference.integer(1)]
                let name = reference.string(0) as NSString
                let width = min(rect.width * 0.3 - labelWidth, ceil(name.size(withAttributes: [.font: font]).width) + 10)
                if width < 22 { break }
                let chip = NSRect(x: graphWidth + labelWidth, y: rect.minY + 2, width: width, height: rect.height - 4)
                style["border"]!.setFill()
                chip.fill()
                style["fill"]!.setFill()
                chip.insetBy(dx: 1, dy: 1).fill()
                draw(name as String, chip.minX + 5, width - 10, style["ink"]!)
                labelWidth += width + 4
            }
            draw(
                data.string(0), graphWidth + labelWidth, rect.width - graphWidth - labelWidth - 280, ink,
                data.flag(8) ? .boldSystemFont(ofSize: font.pointSize) : font)
            draw(data.string(2), rect.width - 272, 104, ink)
            draw(data.string(3), rect.width - 164, 94, ink)
            draw(data.string(1), rect.width - 69, 68, ink, .monospacedSystemFont(ofSize: 11, weight: .regular))
        }
        else {
            let marker = data.string(1)
            let left = CGFloat(data.integer(2)) * 13 + 7
            let badge = data.array(4)
            if !badge.isEmpty {
                NSColor(packedRGB: badge.integer(1)).setFill()
                NSRect(x: left, y: rect.midY - 8, width: 16, height: 16).fill()
                draw(badge.string(0), left + 3, 14, .white, .boldSystemFont(ofSize: 12))
            }
            else if tag == REFS || data.flag(3) {
                draw(marker, left, 23, selected ? ink : colors["accent"])
            }
            draw(
                data.string(0), left + 24, rect.width - left - 29, ink,
                data.flag(3) ? .boldSystemFont(ofSize: font.pointSize) : font)
        }
    }
}

final class ConflictOverview: NSView {
    var marks = [[Double]]()
    var current = -1
    override var isFlipped: Bool { true }
    override func draw(_ dirtyRect: NSRect) {
        guard let colors = (window?.delegate as? DesktopWindow)?.palette else { return }
        colors["canvas"].setFill()
        bounds.fill()
        for (index, mark) in marks.enumerated() {
            (index == current ? colors["accent"] : colors.conflictMark).setFill()
            NSRect(x: 1, y: mark[0] * bounds.height, width: bounds.width - 1, height: max(3, (mark[1] - mark[0]) * bounds.height)).fill()
        }
    }
}
