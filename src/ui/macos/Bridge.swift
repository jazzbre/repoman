import AppKit

extension DesktopWindow {
    func handle(_ message: Payload) -> Any? {
        updating = true
        defer { updating = false }
        let id = message.integer(1)
        let table = tables[id]
        switch message.string(0) {
        case "exit":
            closing = true
            DispatchQueue.main.async { NSApp.terminate(nil) }
        case "show", "reveal":
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            if message.string(0) == "show" { showSplash(message.string(1)) }
        case "layout": return savedLayout()
        case "restore": restore(message[1] as! [String: Any])
        case "drops":
            root.acceptsFolders = message.flag(1)
            if root.acceptsFolders && !pendingFolders.isEmpty {
                send(["folders", pendingFolders])
                pendingFolders.removeAll()
            }
        case "appearance": applyAppearance(message)
        case "enable": setEnabled(id, message.flag(2))
        case "text":
            if id == DESCRIPTION { return body.string }
            return (views[id] as? NSTextField)?.stringValue
        case "set": setText(id, message.string(2))
        case "focus": window.makeFirstResponder(views[id])
        case "range":
            let range =
                id == DESCRIPTION
                ? body.selectedRange() : ((views[id] as? NSTextField)?.currentEditor()?.selectedRange ?? NSRange())
            return [range.location, range.length]
        case "insert":
            let value = message.string(2).replacingOccurrences(of: "\r\n", with: "\n")
            if id == DESCRIPTION {
                let range =
                    message.flag(3)
                    ? NSRange(location: (body.string as NSString).length, length: 0) : body.selectedRange()
                body.insertText(value, replacementRange: range)
            }
            else if let editor = (views[id] as? NSTextField)?.currentEditor() as? NSTextView {
                editor.insertText(value, replacementRange: editor.selectedRange())
            }
            send(["command", id])
        case "visible":
            if message.flag(2) { hidden.remove(id) } else { hidden.insert(id) }
            arrange()
        case "items":
            labels[id] = message[2] as? [String]
            active[id] = message[3] as? Int
            updateItems(id)
        case "index": return active[id]
        case "activity":
            let repositories = message[1] as! [Bool]
            let workspaces = message[2] as! [Bool]
            let changes = message[3] as! [Bool]
            if activity[REPOSITORIES] != repositories || modified != changes {
                activity[REPOSITORIES] = repositories
                modified = changes
                updateItems(REPOSITORIES)
            }
            if activity[WORKSPACE] != workspaces {
                activity[WORKSPACE] = workspaces
                updateItems(WORKSPACE)
            }
            if repositories.contains(true) || workspaces.contains(true) {
                spinner.startAnimation(nil)
            }
            else {
                spinner.stopAnimation(nil)
            }
        case "check":
            let state: NSControl.StateValue = message.flag(2) ? .on : .off
            (views[id] as? NSButton)?.state = state
            menuItems[id]?.state = state
        case "sequence":
            sequence = !message.array(1).isEmpty
            canSkip = message.array(1).flag(1)
            setText(SEQUENCE_LABEL, message.array(1).string(0))
            arrange()
        case "search":
            (views[message.integer(2)] as? NSButton)?.state = message.flag(3) ? .on : .off
            if message.flag(4) { invalidSearches.insert(id) } else { invalidSearches.remove(id) }
            (views[id] as? NSTextField)?.textColor = palette?[message.flag(4) ? "removed_ink" : "ink"]
        case "menu": popup(id, message[2] as! [Payload])
        case "updateMenu":
            for entry in message[1] as! [Payload] {
                currentMenu?.item(withTag: entry.integer(0))?.isEnabled = entry.flag(1)
            }
        case "begin": suspendLayout += 1
        case "end":
            suspendLayout -= 1
            arrange()
        case "relayout": arrange()
        case "copy":
            NSPasteboard.general.clearContents()
            return NSPasteboard.general.setString(message.string(1), forType: .string)
        case "paste": return NSPasteboard.general.string(forType: .string)
        case "focused": return table?.clickedRow
        case "selected": return table?.selected
        case "selection": table?.setSelection(message[2] as! [Int])
        case "all": table?.selectAll(nil)
        case "top": if let table { return table.rows(in: table.visibleRect).location }
        case "conflictRow":
            currentConflictRow = id
            lastConflictRow = message.integer(2)
            conflictOverview.current = message.integer(3)
            conflictOverview.needsDisplay = true
            tables[DIFF]?.needsDisplay = true
            hoveredChange = nil
            updateLineActions()
        case "scroll":
            if let table, table.rows.indices.contains(message.integer(2)) {
                let y = table.rect(ofRow: message.integer(2)).minY
                table.scroll(NSPoint(x: 0, y: min(y, max(0, table.bounds.height - table.visibleRect.height))))
            }
        case "page":
            history = message.flag(1)
            git = message.flag(2)
            inspector = message.integer(3)
            more = message.flag(4)
            bisect = message.flag(5)
            hasRepository = message.flag(6)
            toolbarCommands = message[7] as! [Int]
            bisectFinished = message.flag(8)
            tables[REVISION_FILES]?.applyBackground()
            let currentPage = history ? (message.flag(9) ? REFLOG_PAGE : HISTORY_PAGE_BUTTON) : LOCAL_PAGE
            menuItems[TAB_COMMIT]?.title = git || !hasRepository ? "Commit" : "Revision"
            menuItems[COMMIT_AND_PUSH]?.isHidden = !git || history
            if git { hidden.remove(UNSTAGE) }
            for button in [LOCAL_PAGE, HISTORY_PAGE_BUTTON, REFLOG_PAGE, TAB_COMMIT, TAB_CHANGES, TAB_TREE] {
                (views[button] as? NSButton)?.state =
                    (button == currentPage || button == inspector) ? .on : .off
            }
            arrange()
        case "diff":
            let start = message.integer(7)
            if start == 0 {
                showPictures = false
                split = message.flag(2)
                conflict = message.flag(3)
                canSplit = message.flag(6)
                setText(DIFF_MODE, split ? "Unified" : "Split")
                setText(LFS_CONTENT, message.string(4))
                setText(OLD_LABEL, split ? "Original" : message.array(5).string(0))
                setText(NEW_LABEL, split ? "Modified" : message.array(5).string(1))
                for image in images { image.image = nil }
                selectedDiff = split ? SPLIT_NEW : DIFF
                currentConflictRow = nil
                conflictOverview.marks = message[9] as? [[Double]] ?? []
                conflictOverview.current = -1
                conflictOverview.needsDisplay = true
                diffGeneration = message.integer(8)
                hoveredChange = nil
            }
            let lines = message[1] as! [[Payload]]
            let controls: [Int] = split ? [SPLIT_OLD, SPLIT_NEW] : [DIFF]
            for side in controls.indices {
                let control = controls[side]
                let rows = lines.map { $0[side] }
                let width = rows.reduce(0) { max($0, $1.string(0).utf16.count) }
                tables[control]?.appendDiff(rows, start: start, width: CGFloat(width) * diffFont.pointSize * 0.68 + 120)
            }
            if start == 0 {
                updateLineActions()
                arrange()
            }
        case "actions":
            lineActions = message
            updateLineActions()
        default: assertionFailure(message.string(0))
        }
        return nil
    }
}
