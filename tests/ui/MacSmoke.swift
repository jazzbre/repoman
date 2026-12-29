import AppKit

func testHostConfirmation(_ alert: NSAlert) {
    guard let button = ProcessInfo.processInfo.environment["REPOMAN_TEST_HOST_BUTTON"] else { return }
    precondition(alert.informativeText.contains("example.org (192.0.2.1)"))
    precondition(alert.informativeText.contains("ED25519 fingerprint: SHA256:0123456789012345678901234567890123456789012"))
    precondition(alert.buttons.first?.title == "Cancel")
    DispatchQueue.main.async {
        alert.buttons.first { $0.title == button }!.performClick(nil)
    }
}

func startSmokeTest(_ app: DesktopWindow) {
    guard ProcessInfo.processInfo.environment["REPOMAN_MACOS_UI_TEST"] == "1" else { return }
    func findButton(_ view: NSView, _ title: String) -> NSButton? {
        if let button = view as? NSButton, button.title == title { return button }
        for child in view.subviews {
            if let found = findButton(child, title) { return found }
        }
        return nil
    }
    let testKey = ProcessInfo.processInfo.environment["REPOMAN_TEST_KEY"]!
    func firstInput(_ view: NSView) -> NSTextField? {
        if let field = view as? NSTextField, field.isEditable { return field }
        for child in view.subviews {
            if let input = firstInput(child) { return input }
        }
        return nil
    }
    func checkColors(_ chrome: Int, _ canvas: Int, _ panel: Int, _ field: Int, _ ink: Int, _ accent: Int) {
        func check(_ actual: NSColor?, _ expected: Int) {
            let color = actual!.usingColorSpace(.sRGB)!
            let components = [color.redComponent, color.greenComponent, color.blueComponent].map { Int(($0 * 255).rounded()) }
            precondition(components == [expected >> 16, (expected >> 8) & 255, expected & 255], "Unexpected RGB \(components)")
        }
        check(app.window.backgroundColor, chrome)
        check(app.tables[CHANGES]?.backgroundColor, canvas)
        check(app.tables[SPLIT_NEW]?.backgroundColor, canvas)
        check(app.tables[REFS]?.backgroundColor, panel)
        check(app.body.backgroundColor, field)
        check(app.body.textColor, ink)
        check(app.palette?["accent"], accent)
    }
    var rebaseVerified = false
    var phase = 0
    var ticks = 0
    func button(_ id: Int) -> NSButton { app.views[id] as! NSButton }
    func frame(_ id: Int) -> NSRect {
        let view = app.views[id]!
        precondition(!view.isHidden, "Hidden control \(id)")
        return view.frame
    }
    func checkSearchKeys(_ fieldID: Int) {
        let field = app.views[fieldID] as! NSSearchField
        func pressKey(_ code: UInt16, _ characters: String, _ flags: NSEvent.ModifierFlags = []) {
            let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                windowNumber: app.window.windowNumber, context: nil, characters: characters,
                charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)!
            precondition(app.key(event))
        }
        pressKey(3, "f", .command)
        precondition(field.currentEditor() != nil)
        field.stringValue = "example"
        pressKey(53, "\u{1b}")
        precondition(field.stringValue.isEmpty)
        app.window.makeFirstResponder(nil)
    }
    func checkToolbar(_ actions: [Int]) {
        let controls = [ADD_REPO, REFRESH] + actions + [TITLE, WORKSPACE]
        for (first, second) in zip(controls, controls.dropFirst()) {
            precondition(frame(first).maxX <= frame(second).minX)
        }
        precondition(button(ADD_REPO).title == "Open repo")
        precondition(app.root.bounds.width - frame(WORKSPACE).maxX <= 12)
        precondition(frame(WORKSPACE_LABEL).maxY <= frame(WORKSPACE).minY)
        precondition(frame(WORKSPACE).maxY <= frame(REPOSITORIES).minY)
        precondition(frame(REPOSITORIES).width == app.root.bounds.width)
        precondition(frame(REPOSITORIES).maxY <= frame(SIDEBAR_TITLE).minY)
        precondition(frame(FILE_LIST_MENU).minY == frame(PREPARE).minY)
        precondition(frame(MESSAGE).minX > frame(CHANGES).maxX)
        precondition(frame(COMMIT).maxX == frame(MESSAGE).maxX)
    }
    func press(_ id: Int) {
        precondition(button(id).isEnabled && !button(id).isHidden, "Unavailable button \(id)")
        button(id).performClick(nil)
    }
    func select(_ id: Int) {
        let table = app.tables[id]!
        table.selectRowIndexes([0], byExtendingSelection: false)
    }
    func switchTab(_ index: Int) {
        app.tabs.selectedSegment = index
        app.performCommand(app.tabs)
    }
    Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { timer in
        ticks += 1
        let status = button(STATUS).title
        let ready = status.hasPrefix("Ready")
        if ticks > 350 { fatalError("Timed out at \(phase) with \(status)") }
        let changes = app.tables[CHANGES]!
        let staged = app.tables[STAGED]!
        let diff = app.tables[DIFF]!
        switch phase {
        case 0:
            guard ready, app.tabs.segmentCount == 2 else { return }
            if !app.git { switchTab(0) }
        case 1:
            guard ready, app.git, changes.rows.count == 1 else { return }
            checkToolbar([FETCH, PULL, PUSH, NEW_BRANCH, STASH])
            checkColors(0x040814, 0x0e1420, 0x171d2a, 0x252c39, 0xeee7df, 0xcda991)
            checkSearchKeys(FILE_FILTER)
            precondition(frame(STAGED).maxY >= frame(COMMIT).maxY)
            precondition(changes.visibleRect.width > 100 && changes.visibleRect.height > 24)
            precondition(app.views[STATUS]!.frame.maxY <= app.root.bounds.height)
            select(CHANGES)
        case 2:
            guard app.split, app.tables[SPLIT_NEW]!.rows.count > 600 else { return }
            precondition(frame(OLD_LABEL).maxY <= frame(SPLIT_OLD).minY)
            precondition(frame(SPLIT_NEW).maxY < frame(MESSAGE).minY)
            press(DIFF_MODE)
        case 3:
            guard diff.rows.count > 600, diff.rows.contains(where: { $0.string(0).contains("after") }), app.canSplit
            else { return }
            press(DIFF_MODE)
        case 4:
            guard app.split, let added = app.tables[SPLIT_NEW], added.rows.count > 600,
                let row = added.rows.firstIndex(where: { $0.string(0) == "after" })
            else { return }
            added.scrollRowToVisible(row)
            added.hoverChange(at: row)
            precondition(!app.actionBar.isHidden)
            precondition((app.actionBar.arrangedSubviews.first as? NSButton)?.title == "Stage Block")
            added.selectRowIndexes([row], byExtendingSelection: false)
            guard let stage = app.actionBar.arrangedSubviews.first as? NSButton, stage.title == "Stage Lines" else {
                fatalError("Missing line actions")
            }
            stage.performClick(nil)
        case 5:
            guard ready, staged.rows.count == 1, changes.rows.count == 1 else { return }
            select(STAGED)
        case 6:
            guard button(UNSTAGE).isEnabled, app.lineActions.string(1) == "Unstage",
                let added = app.tables[SPLIT_NEW], let row = added.rows.firstIndex(where: { $0.flag(5) }) else { return }
            added.scrollRowToVisible(row)
            added.hoverChange(at: row)
            guard let unstage = app.actionBar.arrangedSubviews.first as? NSButton, unstage.title == "Unstage Block" else {
                fatalError("Missing hovered block actions")
            }
            unstage.performClick(nil)
        case 7:
            guard ready, changes.rows.count == 1, staged.rows.isEmpty else { return }
            press(HISTORY_PAGE_BUTTON)
        case 8:
            guard app.history, app.tables[HISTORY_LIST]!.rows.count > 0 else { return }
            guard app.tables[REVISION_FILES]!.rows.count > 0 else { return }
            precondition(frame(REVISION_SUMMARY).maxY <= frame(FILES_HEADER).minY)
            precondition(frame(FILES_HEADER).maxY <= frame(REVISION_FILES).minY)
            precondition(app.views[FILES_DIVIDER]!.isHidden)
            select(HISTORY_LIST)
            press(TAB_CHANGES)
        case 9:
            guard app.inspector == TAB_CHANGES, app.canSplit, !app.split else { return }
            precondition(frame(REVISION_TITLE).maxY <= frame(REVISION_FILES).minY)
            press(TAB_TREE)
        case 10:
            guard app.inspector == TAB_TREE, app.tables[REVISION_FILES]!.rows.count > 0 else { return }
            precondition(button(DIFF_MODE).isHidden)
            press(LOCAL_PAGE)
        case 11:
            guard !app.history, ready, button(PREPARE).isEnabled else { return }
            press(PREPARE)
        case 12:
            guard ready, staged.rows.count == 1 else { return }
            let field = app.views[MESSAGE] as! NSTextField
            field.stringValue = "Mac smoke commit"
            app.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
        case 13:
            guard button(COMMIT).isEnabled else { return }
            press(COMMIT)
        case 14:
            guard !button(COMMIT).isEnabled, status.contains("git-project"), !ready else { return }
            precondition(app.tabs.isEnabled && !changes.isEnabled)
            switchTab(1)
        case 15:
            guard !app.git, changes.rows.count == 1 else { return }
            checkToolbar([UPDATE])
            precondition(button(TAB_COMMIT).title == "Revision")
            precondition(button(FETCH).isHidden && !button(UPDATE).isHidden)
            select(CHANGES)
        case 16:
            guard ready, status.contains("svn-project") else { return }
            press(HISTORY_PAGE_BUTTON)
        case 17:
            guard app.history, app.tables[HISTORY_LIST]!.rows.count > 0 else { return }
            switchTab(0)
        case 18:
            guard ready, app.git, staged.rows.isEmpty, changes.rows.isEmpty else { return }
            precondition((app.views[MESSAGE] as! NSTextField).stringValue.isEmpty)
            app.menuItems[NEW_WORKSPACE]!.menu!.performActionForItem(
                at: app.menuItems[NEW_WORKSPACE]!.menu!.index(of: app.menuItems[NEW_WORKSPACE]!))
        case 19:
            guard let sheet = app.window.attachedSheet else { return }
            sheet.cancelOperation(nil)
        case 20:
            guard app.window.attachedSheet == nil, ready else { return }
            switchTab(1)
        case 21:
            guard !app.git, app.history, ready else { return }
            press(LOCAL_PAGE)
        case 22:
            guard !app.history, changes.rows.count == 1, ready else { return }
            select(CHANGES)
            let field = app.views[MESSAGE] as! NSTextField
            field.stringValue = "Mac SVN commit"
            app.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
        case 23:
            guard button(COMMIT).isEnabled, ready else { return }
            press(COMMIT)
        case 24:
            guard changes.rows.isEmpty, ready else { return }
            app.performCommand(app.menuItems[ADD_FROM_URL]!)
        case 25:
            guard let sheet = app.window.attachedSheet else { return }
            sheet.cancelOperation(nil)
        case 26:
            guard app.window.attachedSheet == nil, ready else { return }
            app.performCommand(app.menuItems[ACTIVITY_LOG]!)
        case 27:
            guard let details = app.details.keys.first else { return }
            details.performClose(nil)
        case 28:
            guard app.details.isEmpty, ready else { return }
            switchTab(0)
        case 29:
            guard ready, app.git, button(NEW_BRANCH).isEnabled else { return }
            press(NEW_BRANCH)
        case 30:
            guard let sheet = app.window.attachedSheet, let input = firstInput(sheet.contentView!) else { return }
            input.stringValue = "mac-smoke"
            sheet.defaultButtonCell?.performClick(nil)
        case 31:
            guard app.window.attachedSheet == nil, ready,
                app.tables[REFS]!.rows.contains(where: { $0.string(0).contains("mac-smoke") }) else { return }
            app.performCommand(app.menuItems[SINGLE_MESSAGE_BOX]!)
        case 32:
            guard ready, app.views[MESSAGE]!.isHidden else { return }
            precondition(app.splash == nil)
            app.performCommand(app.menuItems[LIGHT_SCHEME]!)
        case 33:
            guard app.menuItems[LIGHT_SCHEME]?.state == .on else { return }
            checkColors(0xeef1f4, 0xfcfbf9, 0xf2f1ee, 0xffffff, 0x202936, 0x195786)
            app.performCommand(app.menuItems[REPO_SCHEME]!)
        case 34:
            guard app.menuItems[REPO_SCHEME]?.state == .on else { return }
            checkColors(0x09172d, 0x0e213b, 0x142d4b, 0x193954, 0xe0efff, 0x74cdff)
            app.performCommand(app.menuItems[DARK_SCHEME]!)
        case 35:
            guard app.menuItems[DARK_SCHEME]?.state == .on else { return }
            checkColors(0x040814, 0x0e1420, 0x171d2a, 0x252c39, 0xeee7df, 0xcda991)
            let plan: Payload = ["todo", "Rebase order", [["First", "Pick", "First"], ["Second", "Pick", "Second"]],
                ["Pick", "Reword", "Edit", "Squash", "Fixup", "Drop"], ["p", "r", "e", "s", "f", "d"]]
            app.present(["dialog", "Rebase", "", "Apply", false, [plan], ""]) { result in
                let rows = (result as! Payload)[0] as! [Payload]
                precondition(rows.map { $0.integer(0) } == [1, 0])
                precondition(rows[1].string(1) == "Reword")
                rebaseVerified = true
            }
        case 36:
            guard let sheet = app.window.attachedSheet, let action = sheet.initialFirstResponder as? RebaseAction else { return }
            func shortcut(_ key: String, _ keyCode: UInt16, _ modifiers: NSEvent.ModifierFlags) {
                action.keyDown(with: NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0,
                    windowNumber: sheet.windowNumber, context: nil, characters: key, charactersIgnoringModifiers: key,
                    isARepeat: false, keyCode: keyCode)!)
            }
            shortcut("r", 15, [])
            shortcut("\u{f701}", 125, .option)
            sheet.defaultButtonCell?.performClick(nil)
        case 37:
            guard rebaseVerified, app.window.attachedSheet == nil else { return }
            app.performCommand(app.menuItems[GLOBAL_KEYS]!)
        case 38, 40:
            guard let sheet = app.window.attachedSheet, let editor = sheet.initialFirstResponder as? NSTextView else { return }
            if phase == 40 {
                precondition(editor.string == testKey)
                let attributes = try! FileManager.default.attributesOfItem(atPath: testKey)
                precondition(attributes[.posixPermissions] as? Int == 0o644)
            }
            editor.string = testKey
            sheet.defaultButtonCell?.performClick(nil)
        case 39, 41:
            guard let sheet = app.window.attachedSheet, let fix = findButton(sheet.contentView!, "Fix Permissions") else { return }
            precondition(sheet.defaultButtonCell !== fix.cell && fix.keyEquivalent != "\r")
            if phase == 39 { findButton(sheet.contentView!, "Cancel")!.performClick(nil) }
            else { fix.performClick(nil) }
        case 42:
            guard ready, app.window.attachedSheet == nil else { return }
            timer.invalidate()
            print("Mac smoke passed")
            app.window.performClose(nil)
        default: return
        }
        print("Completed phase \(phase) · \(status)")
        fflush(stdout)
        phase += 1
        ticks = 0
    }
}
