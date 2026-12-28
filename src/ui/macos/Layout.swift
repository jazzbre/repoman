import AppKit

extension DesktopWindow {
    var contentTop: CGFloat { 82 }
    var contentBottom: CGFloat { root.bounds.height - 32 }
    var mainLeft: CGFloat { sideWidth + 10 }
    var mainWidth: CGFloat { root.bounds.width - mainLeft - 10 }
    var previewTop: CGFloat { history ? contentTop + (contentBottom - contentTop) * historyRatio + 39 : contentTop }
    var stagingHeight: CGFloat { contentBottom - contentTop }
    func moveDivider(_ id: Int, _ point: NSPoint) {
        guard !disabled.contains(id) else { return }
        switch id {
        case SIDEBAR_DIVIDER: sideWidth = max(185, min(root.bounds.width - 700, point.x))
        case FILES_DIVIDER: filesRatio = max(0.25, min(0.72, (point.x - mainLeft) / mainWidth))
        case INSPECTOR_DIVIDER:
            historyRatio = max(0.24, min(0.68, (point.y - contentTop) / (contentBottom - contentTop)))
        case STAGING_DIVIDER: changesRatio = max(0.2, min(0.8, (point.y - contentTop) / stagingHeight))
        default: return
        }
        arrange()
    }
    func arrange() {
        guard suspendLayout == 0, !views.isEmpty else { return }
        root.needsDisplay = true
        let width = root.bounds.width
        sideWidth = min(sideWidth, max(185, width - 700))
        var visible = Set<Int>()
        func place(_ id: Int, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat = 27) {
            guard let view = views[id], !hidden.contains(id) else { return }
            visible.insert(id)
            let rect = NSRect(x: x, y: y, width: max(1, w), height: max(1, h)).integral
            if view.frame != rect { view.frame = rect }
        }
        func buttons(_ ids: [Int], _ x: CGFloat, _ y: CGFloat) {
            var left = x
            let idealWidths = ids.map { max(56, (views[$0] as? NSButton)?.intrinsicContentSize.width ?? 70) }
            let scale = min(1, (width - x - 10 - CGFloat(ids.count) * 3) / max(1, idealWidths.reduce(0, +)))
            for (id, idealWidth) in zip(ids, idealWidths) {
                let size = floor(idealWidth * scale)
                place(id, left, y, size)
                left += size + 3
            }
        }
        func search(_ field: Int, _ regex: Int, _ recent: Int, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat) {
            place(field, x, y + 2, w - 65, 23)
            place(regex, x + w - 62, y, 32)
            place(recent, x + w - 30, y, 30)
        }
        var toolbarEnd: CGFloat = 8
        for id in [ADD_REPO, REFRESH] + toolbarCommands {
            let itemWidth: CGFloat = id == ADD_REPO ? 78 : id == REFRESH ? 68 : 59
            place(id, toolbarEnd, 2, itemWidth, 44)
            toolbarEnd += itemWidth + 2
        }
        let workspaceLeft = width - 180
        let titleLeft = max(toolbarEnd, width / 2 - 145)
        let titleWidth = min(width / 2 + 145, workspaceLeft - 6) - titleLeft
        place(TITLE, titleLeft, 4, titleWidth, 20)
        place(LOCATION, titleLeft, 25, titleWidth, 18)
        place(WORKSPACE_LABEL, workspaceLeft + 2, 2, 165, 16)
        place(WORKSPACE, workspaceLeft, 18, 170)
        place(REPOSITORIES, 0, 48, width, 31)
        let top = contentTop
        let bottom = contentBottom
        let left = mainLeft
        place(SIDEBAR_TITLE, 13, top + 2, sideWidth - 22)
        place(SIDEBAR_DIVIDER, sideWidth, top, 5, bottom - top)
        place(LOCAL_PAGE, 8, top + 32, sideWidth - 14)
        place(HISTORY_PAGE_BUTTON, 8, top + 60, sideWidth - 14)
        if git { place(REFLOG_PAGE, 8, top + 88, sideWidth - 14) }
        let filterTop = top + (git ? 145 : 117)
        place(BRANCH_LABEL, 13, filterTop - 21, sideWidth - 22, 18)
        search(REF_FILTER, REFERENCE_REGEX, RECENT_REFERENCES, 8, filterTop, sideWidth - 14)
        place(REFS, 8, filterTop + 32, sideWidth - 14, bottom - filterTop - 32)
        let filesWidth = max(195, min(mainWidth - 305, mainWidth * filesRatio))
        let right = left + filesWidth + 12
        let previewWidth = width - right - 10
        let stackOptions = git && previewWidth < 415
        let previewBottom = history ? bottom : bottom - (stackOptions ? 138 : 110)
        if history {
            let titleWidth = min(265, mainWidth * 0.34)
            place(HISTORY_TITLE, left + 3, top + 5, titleWidth - 6, 20)
            if git { place(JUMP_TO_HEAD, left + titleWidth, top, 117) }
            let searchLeft = left + titleWidth + (git ? 121 : 0)
            search(HISTORY_SEARCH, HISTORY_REGEX, RECENT_HISTORY, searchLeft, top, width - searchLeft - 55)
            place(HISTORY_MENU, width - 51, top, 41)
            if bisect {
                place(BISECT_LABEL, left, top + 38, mainWidth - 305, 21)
                buttons(bisectFinished ? [BISECT_RESET] : [BISECT_GOOD, BISECT_BAD, BISECT_SKIP, BISECT_RESET], width - 305, top + 32)
            }
            let listTop = top + (bisect ? 64 : 32)
            place(HISTORY_LIST, left, listTop, mainWidth, previewTop - listTop - (more ? 70 : 41))
            if more { place(LOAD_MORE, width - 185, previewTop - 68, 175) }
            place(INSPECTOR_DIVIDER, left, previewTop - 38, mainWidth, 5)
            buttons([TAB_COMMIT, TAB_CHANGES, TAB_TREE], left, previewTop - 32)
            if inspector == TAB_COMMIT {
                let infoHeight = min(190, max(64, (bottom - previewTop) * 0.46))
                place(CHIP, left + 9, previewTop + 6, 44, 44)
                place(REVISION_SUMMARY, left + 62, previewTop, mainWidth - 62, infoHeight)
                place(FILES_HEADER, left + 4, previewTop + infoHeight + 4, mainWidth - 8, 20)
                place(REVISION_FILES, left, previewTop + infoHeight + 26, mainWidth, bottom - previewTop - infoHeight - 26)
            }
            else {
                place(REVISION_TITLE, left + 3, previewTop, mainWidth - 6, 22)
                place(REVISION_FILES, left, previewTop + 25, filesWidth, bottom - previewTop - 25)
            }
        }
        else {
            if sequence {
                let actionWidth: CGFloat = canSkip ? 207 : 150
                let compact = filesWidth < actionWidth + 95
                place(SEQUENCE_LABEL, left, top + 4, compact ? filesWidth : filesWidth - actionWidth, 21)
                let actionTop = top + (compact ? 24 : 0)
                place(ABORT_SEQUENCE, right - 80, actionTop, 68)
                if canSkip { place(SKIP_SEQUENCE, right - 135, actionTop, 55) }
                place(CONTINUE_SEQUENCE, right - (canSkip ? 219 : 164), actionTop, 84)
            }
            let filesTop = top + (sequence ? (filesWidth < (canSkip ? 302 : 245) ? 54 : 31) : 0)
            search(FILE_FILTER, FILTER_REGEX, RECENT_FILES, left, filesTop, filesWidth)
            let prepareWidth: CGFloat = git ? 78 : 110
            place(CHANGES_LABEL, left + 3, filesTop + 38, filesWidth - prepareWidth - 44, 20)
            place(FILE_LIST_MENU, right - prepareWidth - 51, filesTop + 32, 38)
            place(PREPARE, right - prepareWidth - 12, filesTop + 32, prepareWidth)
            let boundary = max(filesTop + 94, top + stagingHeight * changesRatio)
            let staging = git || !hasRepository
            place(CHANGES, left, filesTop + 63, filesWidth, (staging ? boundary : bottom) - filesTop - 63)
            if staging {
                place(STAGING_DIVIDER, left, boundary + 1, filesWidth, 5)
                place(STAGED_LABEL, left + 3, boundary + 13, filesWidth - 95, 20)
                place(UNSTAGE, right - 102, boundary + 7, 90)
                place(STAGED, left, boundary + 37, filesWidth, bottom - boundary - 37)
            }
            place(MESSAGE, right, previewBottom + 6, previewWidth, 24)
            let bodyY = previewBottom + (hidden.contains(MESSAGE) ? 6 : 34)
            place(DESCRIPTION, right, bodyY, previewWidth, previewBottom + 76 - bodyY)
            if git {
                let optionsY = bottom - (stackOptions ? 60 : 31)
                place(AMEND, right, optionsY, 84)
                place(PUSH_AFTER_COMMIT, right + 86, optionsY, 158)
            }
            place(COMMIT, width - 179, bottom - 31, 169)
        }
        let hasDiff = !history || inspector != TAB_COMMIT
        if hasDiff {
            let headerTop = previewTop + (history ? 25 : 0)
            place(FILES_DIVIDER, right - 9, headerTop, 5, bottom - headerTop)
            let showMode = !history || inspector == TAB_CHANGES
            place(DIFF_LABEL, right + 3, headerTop + 5, previewWidth - (showMode ? 98 : 5), 20)
            if showMode { place(DIFF_MODE, width - 102, headerTop, 92) }
            var y = headerTop + 32
            if conflict {
                place(CONFLICT_POSITION, right, y + 5, previewWidth - 95, 20)
                place(CONFLICT_PREVIOUS, width - 95, y, 40)
                place(CONFLICT_NEXT, width - 53, y, 40)
                y += 31
            }
            if !(views[LFS_CONTENT] as! NSButton).title.isEmpty {
                place(LFS_CONTENT, right, y, previewWidth)
                y += 32
            }
            if showPictures {
                for side in 0...1 {
                    let x = right + CGFloat(side) * previewWidth / 2
                    place(side == 0 ? OLD_LABEL : NEW_LABEL, x, y, previewWidth / 2, 36)
                    images[side].frame = NSRect(
                        x: x, y: y + 39, width: previewWidth / 2 - 2, height: max(1, previewBottom - y - 39))
                }
            }
            else if split {
                place(OLD_LABEL, right + 4, y, previewWidth / 2 - 5, 18)
                place(NEW_LABEL, right + previewWidth / 2 + 4, y, previewWidth / 2 - 5, 18)
                y += 20
                place(SPLIT_OLD, right, y, previewWidth / 2 - 1, previewBottom - y)
                place(SPLIT_NEW, right + previewWidth / 2 + 1, y, previewWidth / 2 - 1, previewBottom - y)
            }
            else {
                place(DIFF, right, y, previewWidth - (conflict ? 8 : 0), previewBottom - y)
                conflictOverview.frame = NSRect(x: right + previewWidth - 8, y: y, width: 8, height: max(1, previewBottom - y))
            }
        }
        conflictOverview.isHidden = !conflict || !visible.contains(DIFF)
        for image in images { image.isHidden = !hasDiff || !showPictures }
        spinner.frame = NSRect(x: 11, y: bottom + 8, width: 16, height: 16)
        place(STATUS, 32, bottom + 1, width - 42, 29)
        for (id, view) in views where view.isHidden == visible.contains(id) { view.isHidden = !visible.contains(id) }
        positionLineActions()
    }
    func savedLayout() -> [String: Any] {
        let frame = window.frame
        return [
            "window": [
                "left": Int(frame.minX), "top": Int(frame.minY), "width": Int(frame.width), "height": Int(frame.height),
                "maximized": window.isZoomed,
            ],
            "panes": [
                "sidebar_width": Int(sideWidth), "files_percent": Int(filesRatio * 100),
                "history_percent": Int(historyRatio * 100), "unstaged_percent": Int(changesRatio * 100),
            ],
        ]
    }
    func restore(_ layout: [String: Any]) {
        if let frame = layout["window"] as? [String: Any] {
            let rect = NSRect(
                x: frame["left"] as? Int ?? 0, y: frame["top"] as? Int ?? 0, width: frame["width"] as? Int ?? 1200,
                height: frame["height"] as? Int ?? 760)
            if let screen = NSScreen.screens.first(where: { $0.visibleFrame.intersects(rect) }) {
                window.setFrame(window.constrainFrameRect(rect, to: screen), display: false)
            }
            if frame["maximized"] as? Bool == true && !window.isZoomed { window.zoom(nil) }
        }
        if let panes = layout["panes"] as? [String: Any] {
            sideWidth = max(185, CGFloat(panes["sidebar_width"] as? Int ?? min(405, Int(root.bounds.width * 0.21))))
            filesRatio = CGFloat(panes["files_percent"] as? Int ?? 43) / 100
            historyRatio = CGFloat(panes["history_percent"] as? Int ?? 49) / 100
            changesRatio = CGFloat(panes["unstaged_percent"] as? Int ?? 50) / 100
        }
        arrange()
    }
}
