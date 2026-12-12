use crate::vcs::history::SEARCH_RANGES;
use super::*;
use workspace::units;

pub(super) struct MenuItem {
    menu: HMENU,
    position: u32,
    caption: Vec<u16>,
    shortcut: Vec<u16>,
    mnemonic: Option<char>,
    on_bar: bool,
    width: u32,
    height: u32,
}

pub(super) unsafe fn configure(
    window: HWND,
    font: HFONT,
    background: HBRUSH,
    option_menus: [HMENU; 2],
) -> Vec<MenuItem> {
    let bar = GetMenu(window);
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
        hbrBack: background,
        ..zeroed()
    };
    SetMenuInfo(bar, &info);
    let popups = option_menus.map(|menu| GetSubMenu(menu, 0));
    for popup in popups {
        SetMenuInfo(
            popup,
            &MENUINFO {
                fMask: MIM_STYLE | MIM_BACKGROUND,
                dwStyle: MNS_MODELESS,
                ..info
            },
        );
    }
    let mut items = Vec::new();
    for menu in std::iter::once(bar)
        .chain((0..GetMenuItemCount(bar)).map(|index| GetSubMenu(bar, index)))
        .chain(popups)
    {
        append_menu_items(window, font, menu, menu == bar, &mut items);
    }
    items
}

pub(super) unsafe fn append_menu_items(
    window: HWND,
    font: HFONT,
    menu: HMENU,
    on_bar: bool,
    items: &mut Vec<MenuItem>,
) {
    let dc = GetDC(window);
    let previous_font = SelectObject(dc, font);
    for index in 0..GetMenuItemCount(menu) {
        let position = index as u32;
        let mut item: MENUITEMINFOW = zeroed();
        item.cbSize = size_of::<MENUITEMINFOW>() as u32;
        item.fMask = MIIM_FTYPE | MIIM_STRING;
        if GetMenuItemInfoW(menu, position, 1, &mut item) == 0 {
            continue;
        }
        let mut buffer = vec![0; item.cch as usize + 1];
        item.dwTypeData = buffer.as_mut_ptr();
        item.cch = buffer.len() as u32;
        if GetMenuItemInfoW(menu, position, 1, &mut item) == 0 {
            continue;
        }
        let text = String::from_utf16_lossy(&buffer[..item.cch as usize]);
        let (caption, shortcut) = text.split_once('\t').unwrap_or((&text, ""));
        let mnemonic = caption
            .split_once('&')
            .and_then(|(_, tail)| tail.chars().next())
            .map(|key| key.to_ascii_lowercase());
        let caption = wide(caption);
        let shortcut = wide(shortcut);
        let measure = |text: &[u16]| {
            let mut bounds: RECT = zeroed();
            DrawTextW(
                dc,
                text.as_ptr(),
                -1,
                &mut bounds,
                DT_CALCRECT | DT_SINGLELINE,
            );
            bounds.right
        };
        let separator = item.fType & MFT_SEPARATOR != 0;
        let width =
            measure(&caption) + measure(&shortcut) + units(window, if on_bar { 10 } else { 42 });
        let height = units(
            window,
            if separator {
                8
            } else if on_bar {
                22
            }
            else {
                25
            },
        );
        item.fMask = MIIM_FTYPE | MIIM_DATA;
        item.fType |= MFT_OWNERDRAW;
        item.dwItemData = items.len();
        if SetMenuItemInfoW(menu, position, 1, &item) != 0 {
            items.push(MenuItem {
                menu,
                position,
                caption,
                shortcut,
                mnemonic,
                on_bar,
                width: width as u32,
                height: height as u32,
            });
        }
    }
    SelectObject(dc, previous_font);
    ReleaseDC(window, dc);
}

impl Window {
    pub fn update_context_menu(&self, enabled: impl Fn(ContextCommand) -> bool) {
        unsafe {
            for position in 0..GetMenuItemCount(self.context_menu) {
                let id = GetMenuItemID(self.context_menu, position);
                if let Some(command) = ContextCommand::from_id(id as i32) {
                    let state = if enabled(command) {
                        MF_ENABLED
                    }
                    else {
                        MF_GRAYED
                    };
                    EnableMenuItem(self.context_menu, id, MF_BYCOMMAND | state);
                }
            }
        }
    }

    pub fn show_context_menu(&self, point: (i32, i32), entries: &[(ContextCommand, String, bool)]) {
        unsafe {
            let menu = self.context_menu;
            EndMenu();
            while GetMenuItemCount(menu) > 0 {
                DeleteMenu(menu, 0, MF_BYPOSITION);
            }
            let mut last_group = None;
            for (command, label, enabled) in entries {
                if last_group
                    .replace(command.menu_group())
                    .is_some_and(|group| group != command.menu_group())
                {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                let state = if *enabled {
                    MF_STRING
                }
                else {
                    MF_STRING | MF_GRAYED
                };
                AppendMenuW(
                    menu,
                    state,
                    *command as usize,
                    wide(&label.replace('&', "&&")).as_ptr(),
                );
            }
            self.track_owner_drawn_menu(menu, point.0, point.1, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON);
        }
    }

    pub fn show_recent_searches(&self, field: i32, recent: &[RecentSearch]) {
        unsafe {
            let menu = self.recent_search_menu;
            EndMenu();
            while GetMenuItemCount(menu) > 0 {
                DeleteMenu(menu, 0, MF_BYPOSITION);
            }
            for (index, entry) in recent.iter().enumerate() {
                let regex_marker = if entry.regex { "\t.*" } else { "" };
                let label = format!("{}{regex_marker}", entry.text.replace('&', "&&").replace('\t', " "));
                AppendMenuW(menu, MF_STRING, (RECENT_SEARCH_PICK + index as i32) as usize, wide(&label).as_ptr());
            }
            if recent.is_empty() {
                AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("No recent searches"));
            }
            let mut bounds: RECT = zeroed();
            GetWindowRect(self.control(field), &mut bounds);
            self.track_owner_drawn_menu(menu, bounds.left, bounds.bottom, TPM_LEFTALIGN | TPM_TOPALIGN);
        }
    }

    unsafe fn track_owner_drawn_menu(&self, menu: HMENU, x: i32, y: i32, flags: u32) {
        // Menu calls can send WM_MEASUREITEM back to main_proc, which borrows the surface.
        let (chrome, font, mut menu_items) = {
            let mut surface = self.surface.borrow_mut();
            (surface.chrome, surface.fonts.normal, std::mem::take(&mut surface.menu_items))
        };
        SetMenuInfo(
            menu,
            &MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_STYLE | MIM_BACKGROUND,
                dwStyle: MNS_MODELESS,
                hbrBack: chrome,
                ..zeroed()
            },
        );
        menu_items.retain(|entry| entry.menu != menu);
        append_menu_items(self.handle, font, menu, false, &mut menu_items);
        self.surface.borrow_mut().menu_items = menu_items;
        TrackPopupMenuEx(menu, flags, x, y, self.handle, null());
    }

    pub fn show_history_menu(&self, options: HistoryOptions, git: bool) {
        let git_options = [
            (SHOW_REMOTES, options.show_remotes),
            (SHOW_TAGS, options.show_tags),
            (SHOW_STASHES, options.show_stashes),
            (SHOW_OTHER_REFS, options.show_other_refs),
            (FIRST_PARENT, options.first_parent),
        ];
        unsafe {
            let menu = GetSubMenu(self.history_menu, 0);
            for (id, _) in git_options {
                EnableMenuItem(menu, id as u32, if git { MF_ENABLED } else { MF_GRAYED });
            }
        }
        let ranges = SEARCH_RANGES.iter().enumerate().map(|(index, range)| (SEARCH_RANGE_FIRST + index as i32, *range == options.search_range));
        let checks: Vec<(i32, bool)> = git_options.into_iter().chain(ranges).collect();
        self.show_option_menu(self.history_menu, HISTORY_MENU, &checks);
    }

    pub fn show_file_list_menu(&self, options: FileListOptions) {
        let sort = match options.sort {
            FileSort::Path => SORT_PATH,
            FileSort::Filename => SORT_FILENAME,
            FileSort::Status => SORT_STATUS,
            FileSort::Extension => SORT_EXTENSION,
        };
        self.show_option_menu(self.file_list_menu, FILE_LIST_MENU, &[
            (VIEW_LIST, !options.tree),
            (VIEW_TREE, options.tree),
            (HIDE_UNTRACKED, options.hide_untracked),
            (SHOW_IGNORED, options.show_ignored),
            (SORT_PATH, sort == SORT_PATH),
            (SORT_FILENAME, sort == SORT_FILENAME),
            (SORT_STATUS, sort == SORT_STATUS),
            (SORT_EXTENSION, sort == SORT_EXTENSION),
            (SORT_DESCENDING, options.descending),
        ]);
    }

    fn show_option_menu(&self, options_menu: HMENU, button: i32, checks: &[(i32, bool)]) {
        unsafe {
            let menu = GetSubMenu(options_menu, 0);
            for &(id, checked) in checks {
                let check_state = if checked { MF_CHECKED } else { MF_UNCHECKED };
                CheckMenuItem(menu, id as u32, check_state);
            }
            let mut bounds: RECT = zeroed();
            GetWindowRect(self.control(button), &mut bounds);
            TrackPopupMenuEx(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN,
                bounds.left,
                bounds.bottom,
                self.handle,
                null(),
            );
        }
    }
}

impl MenuItem {
    pub(super) fn measure(&self, item: &mut MEASUREITEMSTRUCT) {
        item.itemWidth = self.width;
        item.itemHeight = self.height;
    }

    pub(super) unsafe fn draw(&self, window: HWND, font: HFONT, item: &DRAWITEMSTRUCT) {
        let colors = palette();
        let dc = item.hDC;
        let saved = SaveDC(dc);
        let highlighted = item.itemState & (ODS_HOTLIGHT | ODS_SELECTED) != 0;
        let disabled = item.itemState & (ODS_GRAYED | ODS_DISABLED) != 0;
        let mut area = item.rcItem;
        fill(
            dc,
            area,
            if highlighted && !disabled {
                colors.selected
            }
            else {
                colors.chrome
            },
        );
        if self.caption.len() == 1 {
            let middle = (area.top + area.bottom) / 2;
            fill(
                dc,
                rect(
                    area.left + units(window, 8),
                    middle,
                    area.right - units(window, 8),
                    middle + 1,
                ),
                colors.edge,
            );
        }
        else {
            SetBkMode(dc, TRANSPARENT as i32);
            SelectObject(dc, font);
            SetTextColor(
                dc,
                if disabled {
                    colors.disabled
                }
                else {
                    colors.ink
                },
            );
            let mut flags = DT_VCENTER | DT_SINGLELINE;
            if item.itemState & ODS_NOACCEL != 0 {
                flags |= DT_HIDEPREFIX;
            }
            if self.on_bar {
                flags |= DT_CENTER;
            }
            else {
                if item.itemState & ODS_CHECKED != 0 {
                    dot(
                        dc,
                        colors.accent,
                        area.left + units(window, 9),
                        (area.top + area.bottom) / 2,
                        units(window, 3),
                    );
                }
                area.left += units(window, 20);
                area.right -= units(window, 10);
            }
            DrawTextW(dc, self.caption.as_ptr(), -1, &mut area, flags);
            if self.shortcut.len() > 1 {
                if !highlighted && !disabled {
                    SetTextColor(dc, colors.muted);
                }
                DrawTextW(dc, self.shortcut.as_ptr(), -1, &mut area, flags | DT_RIGHT);
            }
        }
        RestoreDC(dc, saved);
    }
}

pub(super) unsafe fn mnemonic_result(menu: HMENU, key: u16, items: &[MenuItem]) -> Option<isize> {
    let key = char::from_u32(u32::from(key))?.to_ascii_lowercase();
    let mut matches = items.iter().filter(|item| {
        item.menu == menu
            && item.mnemonic == Some(key)
            && GetMenuState(menu, item.position, MF_BYPOSITION) & (MF_DISABLED | MF_GRAYED) == 0
    });
    let first = matches.next()?;
    let mut position = first.position;
    let mut action = MNC_EXECUTE;
    let mut previous = first;
    for next in matches {
        action = MNC_SELECT;
        if GetMenuState(menu, previous.position, MF_BYPOSITION) & MF_HILITE != 0 {
            position = next.position;
            break;
        }
        previous = next;
    }
    Some(((action << 16) | position) as isize)
}
