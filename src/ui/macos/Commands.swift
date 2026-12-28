import AppKit

extension DesktopWindow {
    func configureMenus() {
        let bar = NSMenu()
        func menu(_ title: String) -> NSMenu {
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            bar.addItem(item)
            let menu = NSMenu(title: title)
            menu.autoenablesItems = false
            item.submenu = menu
            return menu
        }
        func add(_ menu: NSMenu, _ id: Int, _ title: String, _ key: String = "") {
            let item = menu.addItem(withTitle: title, action: #selector(performCommand), keyEquivalent: key)
            item.tag = id
            item.target = self
            menuItems[id] = item
        }
        let app = menu("repoman")
        app.addItem(
            withTitle: "About repoman", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
            keyEquivalent: "")
        app.addItem(.separator())
        app.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        app.addItem(withTitle: "Hide repoman", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        add(app, EXIT, "Quit repoman", "q")
        let workspace = menu("Workspace")
        add(workspace, OPEN_REPOSITORY, "Open Repository…", "o")
        add(workspace, ADD_FROM_URL, "Add from URL…")
        add(workspace, REMOVE_REPOSITORY, "Remove from Workspace…")
        workspace.addItem(.separator())
        add(workspace, NEW_WORKSPACE, "New Workspace…", "n")
        add(workspace, RENAME_WORKSPACE, "Rename Workspace…")
        add(workspace, REMOVE_WORKSPACE, "Remove Workspace…")
        let edit = menu("Edit")
        edit.autoenablesItems = true
        for (title, action, key) in [
            ("Undo", "undo:", "z"), ("Redo", "redo:", "Z"), ("Cut", "cut:", "x"), ("Copy", "copy:", "c"),
            ("Paste", "paste:", "v"), ("Select All", "selectAll:", "a"),
        ] {
            edit.addItem(withTitle: title, action: NSSelectorFromString(action), keyEquivalent: key)
        }
        let repository = menu("Repository")
        add(repository, MENU_REFRESH, "Refresh", "r")
        add(repository, SELECT_ALL_CHANGES, "Select All Changes")
        add(repository, STAGE_ALL, "Stage All", "S")
        add(repository, UNSTAGE_ALL, "Unstage All", "U")
        add(repository, COMMIT_AND_PUSH, "Commit and Push")
        add(repository, CLEAN_UP, "Clean Up…")
        add(repository, RESET_ALL_CHANGES, "Reset All Changes…")
        add(repository, CLEAN_UNTRACKED, "Clean Untracked Files…")
        repository.addItem(.separator())
        add(repository, LFS_FETCH, "Fetch LFS Objects")
        add(repository, LFS_PULL, "Pull LFS Objects")
        add(repository, LFS_PRUNE, "Prune LFS Objects")
        add(repository, LFS_LOCKS, "LFS Locks…")
        repository.addItem(.separator())
        add(repository, REPOSITORY_INFO, "Repository Info…", "i")
        add(repository, ACTIVITY_LOG, "Activity Log…", "l")
        let view = menu("View")
        for (index, id) in [LOCAL_PAGE, HISTORY_PAGE_BUTTON, TAB_COMMIT, TAB_CHANGES, TAB_TREE].enumerated() {
            add(view, id, ["Local Changes", "History", "Commit", "Changes", "File Tree"][index], String(index + 1))
        }
        add(view, JUMP_TO_HEAD, "Jump to HEAD", "H")
        let keys = menu("SSH Keys")
        add(keys, GLOBAL_KEYS, "Global…")
        add(keys, WORKSPACE_KEYS, "Workspace…")
        add(keys, REPOSITORY_KEYS, "Repository…")
        add(keys, FORGET_PASSPHRASE, "Forget Passphrase…")
        let settings = menu("Settings")
        add(settings, DARK_SCHEME, "Dark")
        add(settings, LIGHT_SCHEME, "Light")
        add(settings, REPO_SCHEME, "Repo")
        settings.addItem(.separator())
        add(settings, INTERFACE_FONT, "Interface Font and Size…")
        add(settings, DIFF_FONT, "Diff Font and Size…")
        add(settings, SINGLE_MESSAGE_BOX, "Single Commit Message Box")
        settings.addItem(.separator())
        add(settings, SAVE_SETTINGS_AGAIN, "Save Settings Again")
        add(settings, RECOVER_SETTINGS, "Recover Settings…")
        let windows = menu("Window")
        windows.autoenablesItems = true
        NSApp.windowsMenu = windows
        windows.addItem(withTitle: "Minimize", action: #selector(NSWindow.miniaturize(_:)), keyEquivalent: "m")
        windows.addItem(withTitle: "Zoom", action: #selector(NSWindow.zoom(_:)), keyEquivalent: "")
        NSApp.mainMenu = bar
    }
    func key(_ event: NSEvent) -> Bool {
        guard window.isKeyWindow, window.attachedSheet == nil else { return false }
        let flags = event.modifierFlags.intersection([.command, .shift, .option, .control])
        let key = event.charactersIgnoringModifiers?.lowercased()
        let shift = flags.contains(.shift)
        if event.keyCode == 48, flags.contains(.control), tabs.segmentCount > 0, tabs.isEnabled {
            tabs.selectedSegment = (tabs.selectedSegment + (shift ? -1 : 1) + tabs.segmentCount) % tabs.segmentCount
            performCommand(tabs)
            return true
        }
        if event.keyCode == 96 {
            send(["command", REFRESH])
            return true
        }
        if event.keyCode == 98, conflict {
            send(["command", shift ? CONFLICT_PREVIOUS : CONFLICT_NEXT])
            return true
        }
        if !flags.contains(.command), [125, 36, 76, 53].contains(event.keyCode) {
            for (fieldID, recentID) in [(REF_FILTER, RECENT_REFERENCES), (FILE_FILTER, RECENT_FILES), (HISTORY_SEARCH, RECENT_HISTORY)] {
                guard let field = views[fieldID] as? NSSearchField, field.isEnabled,
                    let editor = field.currentEditor(), editor === window.firstResponder else { continue }
                switch event.keyCode {
                case 125: send(["command", recentID])
                case 53:
                    field.stringValue = ""
                    send(["command", fieldID])
                default: send(["remember", fieldID])
                }
                return true
            }
        }
        guard flags.contains(.command) else { return false }
        if key == "w" {
            window.performClose(nil)
            return true
        }
        if key == "," {
            NSApp.mainMenu?.item(withTitle: "Settings")?.submenu?.popUp(
                positioning: nil, at: NSEvent.mouseLocation, in: nil)
            return true
        }
        if key == "f" {
            if let field = views[history ? HISTORY_SEARCH : FILE_FILTER] as? NSSearchField, field.isEnabled {
                field.selectText(nil)
            }
            return true
        }
        if [36, 76].contains(event.keyCode), !history {
            send(["command", flags.contains(.option) && git ? COMMIT_AND_PUSH : COMMIT])
            return true
        }
        if let table = window.firstResponder as? RepositoryTable, table.isEnabled {
            let id = table.tag
            if key == "a" && [CHANGES, STAGED].contains(id) {
                send(["command", SELECT_ALL_CHANGES])
                return true
            }
            if key == "c" {
                if table.isDiff {
                    send(["copy", id, shift])
                }
                else {
                    send([
                        "shortcut", id,
                        id == REFS ? "branch" : id == HISTORY_LIST ? "revision" : shift ? "full" : "copy",
                    ])
                }
                return true
            }
            if key == "v" && [CHANGES, STAGED].contains(id) {
                send(["shortcut", id, "paste"])
                return true
            }
        }
        if key == "v", let editor = window.firstResponder as? NSTextView {
            if editor == body {
                send(["paste", DESCRIPTION])
                return true
            }
            if editor == (views[MESSAGE] as? NSTextField)?.currentEditor() {
                send(["paste", MESSAGE])
                return true
            }
        }
        return false
    }
    func popup(_ control: Int, _ entries: [Payload]) {
        let menu = NSMenu()
        menu.autoenablesItems = false
        var group: Int?
        for entry in entries {
            if entry.count > 4 {
                if let group, group != entry.integer(4) { menu.addItem(.separator()) }
                group = entry.integer(4)
            }
            let title = entry.string(1).components(separatedBy: "\t")[0].replacingOccurrences(
                of: "File Explorer", with: "Finder")
            let item = menu.addItem(withTitle: title, action: #selector(performCommand), keyEquivalent: "")
            item.target = self
            item.tag = entry.integer(0)
            item.isEnabled = entry.flag(2)
            item.state = entry.flag(3) ? .on : .off
        }
        if menu.items.isEmpty {
            let empty = menu.addItem(withTitle: "No Recent Searches", action: nil, keyEquivalent: "")
            empty.isEnabled = false
        }
        currentMenu = menu
        let point = NSEvent.mouseLocation
        DispatchQueue.main.async {
            if let view = self.views[control] {
                menu.popUp(positioning: nil, at: NSPoint(x: 0, y: view.bounds.minY), in: view)
            }
            else {
                menu.popUp(positioning: nil, at: point, in: nil)
            }
            if self.currentMenu === menu { self.currentMenu = nil }
        }
    }
    func setEnabled(_ id: Int, _ enabled: Bool) {
        if enabled { disabled.remove(id) } else { disabled.insert(id) }
        menuItems[id]?.isEnabled = enabled
        (views[id] as? NSControl)?.isEnabled = enabled
        tables[id]?.isEnabled = enabled
        if id == DESCRIPTION { body.isEditable = enabled }
        if id == REPOSITORIES { tabs.isEnabled = enabled }
        if id == COMMIT { setEnabled(COMMIT_AND_PUSH, enabled) }
        if id == REF_FILTER {
            setEnabled(REFERENCE_REGEX, enabled)
            setEnabled(RECENT_REFERENCES, enabled)
        }
        if id == FILE_FILTER {
            setEnabled(FILTER_REGEX, enabled)
            setEnabled(RECENT_FILES, enabled)
        }
        if id == HISTORY_SEARCH {
            setEnabled(HISTORY_REGEX, enabled)
            setEnabled(RECENT_HISTORY, enabled)
        }
    }
    func updateItems(_ id: Int) {
        let names = labels[id] ?? []
        let busy = activity[id] ?? []
        let selected = active[id] ?? -1
        if id == REPOSITORIES { tabs.segmentCount = names.count } else { workspace.removeAllItems() }
        for (index, name) in names.enumerated() {
            var title = name
            if id == REPOSITORIES && modified.indices.contains(index) && modified[index] { title += " *" }
            if busy.indices.contains(index) && busy[index] { title += " …" }
            if id == WORKSPACE {
                workspace.addItem(withTitle: title)
            }
            else {
                tabs.setLabel(title, forSegment: index)
                tabs.setWidth(min(245, max(80, CGFloat(title.count) * 8 + 28)), forSegment: index)
            }
        }
        if id == WORKSPACE {
            workspace.selectItem(at: selected)
        }
        else {
            tabs.selectedSegment = selected
            tabs.sizeToFit()
            if selected >= 0 && selected < tabs.segmentCount {
                let x = (0..<selected).reduce(CGFloat.zero) { $0 + tabs.width(forSegment: $1) }
                tabs.scrollToVisible(
                    NSRect(x: x, y: 0, width: tabs.width(forSegment: selected), height: tabs.bounds.height))
            }
        }
    }
    func setText(_ id: Int, _ value: String) {
        let text = value.replacingOccurrences(of: "\r\n", with: "\n")
        if id == TITLE { window.title = text.isEmpty ? "repoman" : "\(text) — repoman" }
        if id == DESCRIPTION || id == REVISION_SUMMARY {
            let editor = id == DESCRIPTION ? body : summary
            if editor.string != text {
                editor.string = text
                editor.scrollToBeginningOfDocument(nil)
            }
        }
        else if let button = views[id] as? NSButton {
            button.title = text
            button.toolTip = text
        }
        else if let field = views[id] as? NSTextField, field.stringValue != text {
            field.stringValue = text
            field.toolTip = text
        }
    }
    func applyAppearance(_ message: Payload) {
        let settings = message[1] as! [String: Any]
        let scheme = settings["scheme"] as? String ?? "Dark"
        NSApp.appearance = NSAppearance(named: scheme == "Light" ? .aqua : .darkAqua)
        applyColors(DesktopPalette(message))
        for (id, name) in [(INTERFACE_FONT, "interface_font"), (DIFF_FONT, "diff_font")] {
            let choice = settings[name] as? [String: Any] ?? [:]
            let size = CGFloat(choice["points"] as? Int ?? 10)
            let font = NSFont(name: choice["family"] as? String ?? "", size: size)
            if id == INTERFACE_FONT {
                interfaceFont = font ?? .systemFont(ofSize: max(13, size))
            }
            else {
                diffFont = font ?? .monospacedSystemFont(ofSize: max(12, size), weight: .regular)
            }
        }
        for (id, name) in [(DARK_SCHEME, "Dark"), (LIGHT_SCHEME, "Light"), (REPO_SCHEME, "Repo")] {
            menuItems[id]?.state = scheme == name ? .on : .off
        }
        for view in views.values { (view as? NSControl)?.font = interfaceFont }
        for id in [TITLE, BRANCH_LABEL, HISTORY_TITLE, CHANGES_LABEL, STAGED_LABEL, SIDEBAR_TITLE, FILES_HEADER] {
            (views[id] as? NSControl)?.font = .boldSystemFont(ofSize: interfaceFont.pointSize)
        }
        for id in [LOCATION, WORKSPACE_LABEL, OLD_LABEL, NEW_LABEL, ADD_REPO, REFRESH, FETCH, PULL, PUSH, UPDATE, NEW_BRANCH, STASH] {
            (views[id] as? NSControl)?.font = .systemFont(ofSize: min(12, interfaceFont.pointSize))
        }
        (views[CHIP] as? NSTextField)?.font = .boldSystemFont(ofSize: 18)
        for table in tables.values {
            table.rowHeight = table.isDiff ? diffFont.pointSize + 7 : max(23, interfaceFont.pointSize + 9)
            table.needsDisplay = true
        }
        body.font = interfaceFont
        summary.font = interfaceFont
        arrange()
    }
}

extension DesktopWindow {
    func lineActionRow(_ table: RepositoryTable) -> Int {
        if let hoveredChange { return hoveredChange.row }
        if conflict { return currentConflictRow ?? -1 }
        return table.selectedRow
    }
    func updateLineActions() {
        for view in actionBar.arrangedSubviews { view.removeFromSuperview() }
        guard let table = tables[hoveredChange?.control ?? selectedDiff], table.isEnabled,
            lineActionRow(table) >= 0, lineActions.count > 4 else {
            actionBar.isHidden = true
            return
        }
        let ids = lineActions[4] as! [Int]
        func add(_ index: Int, _ title: String) {
            let button = CommandButton(title: title, target: self, action: #selector(applyLines))
            button.tag = ids[index]
            actionBar.addArrangedSubview(button)
        }
        if conflict && lineActions.flag(3) {
            add(2, "Ours")
            add(3, "Theirs")
            add(4, "Both")
        }
        else if canSplit {
            let scope = hoveredChange == nil ? " Lines" : " Block"
            if !lineActions.string(1).isEmpty { add(0, lineActions.string(1) + scope) }
            if lineActions.flag(2) { add(1, "Discard" + scope + "…") }
        }
        positionLineActions()
    }
    func positionLineActions() {
        actionBar.isHidden = true
        guard !history, !showPictures, !actionBar.arrangedSubviews.isEmpty,
            let table = tables[hoveredChange?.control ?? selectedDiff], !table.scroller.isHidden else { return }
        let row = lineActionRow(table)
        guard table.rows.indices.contains(row) else { return }
        let line = table.rect(ofRow: row)
        guard line.intersects(table.visibleRect) else { return }
        let pane = table.scroller.frame
        let width = min(pane.width - 8, actionBar.fittingSize.width)
        let y = table.convert(line, to: root).minY
        actionBar.frame = NSRect(x: pane.maxX - width - 6, y: max(pane.minY, min(pane.maxY - 26, y)), width: width, height: 26)
        actionBar.isHidden = false
    }
    @objc func applyLines(_ sender: NSButton) {
        guard let table = tables[hoveredChange?.control ?? selectedDiff], table.isEnabled else { return }
        let row = lineActionRow(table)
        guard table.rows.indices.contains(row) else { return }
        send(["lineAction", table.tag, row, sender.tag, hoveredChange != nil, diffGeneration])
    }
}
