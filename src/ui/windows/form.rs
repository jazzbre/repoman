use super::*;
use crate::vcs::rebase::{TodoAction, TodoItem, TODO_ACTIONS};

const FIRST_FIELD_ID: i32 = 400;
const DIALOG_WIDTH: i16 = 320;
const MARGIN: i16 = 9;
const LABEL_WIDTH: i16 = 44;
const CONTROL_LEFT: i16 = MARGIN + LABEL_WIDTH + 5;
const CONTROL_WIDTH: i16 = DIALOG_WIDTH - CONTROL_LEFT - MARGIN;
const FULL_WIDTH: i16 = DIALOG_WIDTH - 2 * MARGIN;
const BUTTON_WIDTH: i16 = 50;
const NOTE_CHARACTERS_PER_LINE: usize = 64;
const BUTTON_CLASS: u16 = 0x80;
const EDIT_CLASS: u16 = 0x81;
const STATIC_CLASS: u16 = 0x82;
const LIST_CLASS: u16 = 0x83;
const COMBO_CLASS: u16 = 0x85;
const CHECKLIST_VISIBLE_ROWS: usize = 10;
const CHECKLIST_ROW_HEIGHT: i16 = 12;
const TODO_VISIBLE_ROWS: i16 = 10;
const TODO_ACTION_ID: i32 = 600;
const TODO_UP_ID: i32 = 601;
const TODO_DOWN_ID: i32 = 602;
const TODO_MESSAGE_ID: i32 = 603;
const SS_RIGHT: u32 = 0x2;
const SS_NOPREFIX: u32 = 0x80;
const SS_ENDELLIPSIS: u32 = 0x4000;

struct FormDialog {
    owner: usize,
    form: Form,
    confirmed: bool,
    suggestions: Vec<String>,
}

fn field_id(index: usize) -> i32 {
    FIRST_FIELD_ID + index as i32
}

fn push_text(words: &mut Vec<u16>, text: &str) {
    words.extend(text.encode_utf16());
    words.push(0);
}

fn push_item(words: &mut Vec<u16>, class: u16, text: &str, id: i32, style: u32, bounds: [i16; 4]) {
    if words.len() % 2 == 1 {
        words.push(0);
    }
    let style = style | WS_CHILD | WS_VISIBLE;
    words.extend([style as u16, (style >> 16) as u16, 0, 0]);
    words.extend(bounds.map(|value| value as u16));
    words.extend([id as u16, 0xFFFF, class]);
    push_text(words, text);
    words.push(0);
    words[4] += 1;
}

fn push_label(words: &mut Vec<u16>, label: &str, top: i16) {
    push_item(words, STATIC_CLASS, label, -1, SS_RIGHT, [MARGIN, top, LABEL_WIDTH, 10]);
}

fn note_lines(text: &str) -> i16 {
    text.lines()
        .map(|line| line.chars().count().div_ceil(NOTE_CHARACTERS_PER_LINE).max(1))
        .sum::<usize>()
        .max(1) as i16
}

fn template(form: &Form) -> Vec<u32> {
    let style = DS_SETFONT as u32 | DS_MODALFRAME as u32 | DS_CENTER as u32 | WS_CAPTION | WS_SYSMENU | WS_POPUP;
    let mut words = vec![style as u16, (style >> 16) as u16, 0, 0, 0, 0, 0, DIALOG_WIDTH as u16, 0, 0, 0];
    push_text(&mut words, &form.title);
    words.push(9);
    push_text(&mut words, "Segoe UI");
    let mut top: i16 = 8;
    if !form.intro.is_empty() {
        push_item(&mut words, STATIC_CLASS, &form.intro, -1, SS_NOPREFIX, [MARGIN, top, FULL_WIDTH, 12]);
        top += 19;
    }
    for (index, field) in form.fields.iter().enumerate() {
        let id = field_id(index);
        match field {
            Field::Text { label, value, lines, .. } => {
                let multiline = *lines > 1;
                let height = if multiline { 10 * *lines as i16 + 4 } else { 13 };
                let style = if multiline {
                    (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL
                }
                else {
                    ES_AUTOHSCROLL as u32
                };
                push_label(&mut words, label, top + 2);
                push_item(&mut words, EDIT_CLASS, value, id, style | WS_TABSTOP, [CONTROL_LEFT, top, CONTROL_WIDTH, height]);
                top += height + 6;
            }
            Field::Choice { label, .. } => {
                push_label(&mut words, label, top + 2);
                let style = (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32 | WS_VSCROLL | WS_TABSTOP;
                push_item(&mut words, COMBO_CLASS, "", id, style, [CONTROL_LEFT, top, CONTROL_WIDTH, 150]);
                top += 20;
            }
            Field::Value { label, value } => {
                push_label(&mut words, label, top);
                let style = SS_NOPREFIX | SS_ENDELLIPSIS;
                push_item(&mut words, STATIC_CLASS, value, id, style, [CONTROL_LEFT, top, CONTROL_WIDTH, 10]);
                top += 15;
            }
            Field::Check { label, enabled_by, .. } => {
                let indent = if enabled_by.is_some() { 12 } else { 0 };
                let bounds = [CONTROL_LEFT + indent, top, CONTROL_WIDTH - indent, 12];
                push_item(&mut words, BUTTON_CLASS, label, id, BS_AUTOCHECKBOX as u32 | WS_TABSTOP, bounds);
                top += 15;
            }
            Field::Checklist { label, items, .. } => {
                push_label(&mut words, label, top + 2);
                let height = CHECKLIST_ROW_HEIGHT * items.len().clamp(3, CHECKLIST_VISIBLE_ROWS) as i16 + 4;
                let style = (LBS_MULTIPLESEL | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT | LBS_OWNERDRAWFIXED) as u32 | WS_VSCROLL | WS_BORDER | WS_TABSTOP;
                push_item(&mut words, LIST_CLASS, "", id, style, [CONTROL_LEFT, top, CONTROL_WIDTH, height]);
                top += height + 6;
            }
            Field::Todo(_) => {
                let height = CHECKLIST_ROW_HEIGHT * TODO_VISIBLE_ROWS + 4;
                let style = (LBS_NOTIFY | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT | LBS_OWNERDRAWFIXED) as u32 | WS_VSCROLL | WS_BORDER | WS_TABSTOP;
                push_item(&mut words, LIST_CLASS, "", id, style, [MARGIN, top, FULL_WIDTH, height]);
                top += height + 6;
                push_label(&mut words, "&Action:", top + 2);
                let combo = (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32 | WS_VSCROLL | WS_TABSTOP;
                push_item(&mut words, COMBO_CLASS, "", TODO_ACTION_ID, combo, [CONTROL_LEFT, top, 70, 120]);
                let down_left = DIALOG_WIDTH - MARGIN - BUTTON_WIDTH;
                push_item(&mut words, BUTTON_CLASS, "Move &Down", TODO_DOWN_ID, BS_PUSHBUTTON as u32 | WS_TABSTOP, [down_left, top - 1, BUTTON_WIDTH, 15]);
                push_item(&mut words, BUTTON_CLASS, "Move &Up", TODO_UP_ID, BS_PUSHBUTTON as u32 | WS_TABSTOP, [down_left - 4 - BUTTON_WIDTH, top - 1, BUTTON_WIDTH, 15]);
                top += 20;
                push_label(&mut words, "&Message:", top + 2);
                let edit = (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL | WS_TABSTOP;
                push_item(&mut words, EDIT_CLASS, "", TODO_MESSAGE_ID, edit, [CONTROL_LEFT, top, CONTROL_WIDTH, 44]);
                top += 50;
            }
            Field::Note(text) if note_lines(text) > 5 => {
                let style = (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32 | WS_VSCROLL | WS_TABSTOP;
                push_item(&mut words, EDIT_CLASS, text, id, style, [MARGIN, top + 2, FULL_WIDTH, 62]);
                top += 69;
            }
            Field::Note(text) => {
                let height = 10 * note_lines(text);
                push_item(&mut words, STATIC_CLASS, text, id, SS_NOPREFIX, [MARGIN, top + 2, FULL_WIDTH, height]);
                top += height + 7;
            }
        }
    }
    top += 6;
    let cancel_left = DIALOG_WIDTH - MARGIN - BUTTON_WIDTH;
    let confirm_width = BUTTON_WIDTH.max(form.confirm.label().len() as i16 * 4 + 8);
    let confirm_left = cancel_left - 6 - confirm_width;
    let button_style = |default: bool| WS_TABSTOP | if default { BS_DEFPUSHBUTTON as u32 } else { BS_PUSHBUTTON as u32 };
    let cancel = form.confirm.cancel_by_default();
    push_item(&mut words, BUTTON_CLASS, form.confirm.label(), IDOK, button_style(!cancel), [confirm_left, top, confirm_width, 16]);
    push_item(&mut words, BUTTON_CLASS, "Cancel", IDCANCEL, button_style(cancel), [cancel_left, top, BUTTON_WIDTH, 16]);
    words[8] = (top + 16 + 8) as u16;
    let mut aligned = vec![0u32; words.len().div_ceil(2)];
    unsafe {
        std::ptr::copy_nonoverlapping(words.as_ptr(), aligned.as_mut_ptr().cast::<u16>(), words.len());
    }
    aligned
}

unsafe fn fill_choice(window: HWND, form: &Form, index: usize) {
    let Field::Choice { options, selected, filtered_by, .. } = &form.fields[index] else {
        return;
    };
    let id = field_id(index);
    let shown = combo_text(window, id);
    let preferred = if shown.is_empty() { selected.as_str() } else { shown.as_str() };
    let parent = filtered_by.map(|source| combo_text(window, field_id(source)));
    let (visible, chosen) = crate::ui::commands::choice_options(options, preferred, parent.as_deref());
    SendDlgItemMessageW(window, id, CB_RESETCONTENT, 0, 0);
    for option in &visible {
        SendDlgItemMessageW(window, id, CB_ADDSTRING, 0, wide(option).as_ptr() as isize);
    }
    SendDlgItemMessageW(window, id, CB_SETCURSEL, chosen, 0);
}

unsafe fn update_dependents(window: HWND, form: &Form, changed: usize) {
    for (index, field) in form.fields.iter().enumerate() {
        match field {
            Field::Choice { filtered_by: Some(source), .. } if *source == changed => fill_choice(window, form, index),
            Field::Check { enabled_by: Some(source), .. } if *source == changed => {
                EnableWindow(GetDlgItem(window, field_id(index)), is_checked(window, field_id(*source)) as i32);
            }
            _ => {}
        }
    }
}

unsafe fn suggest_values(window: HWND, state: &mut FormDialog, changed: usize) {
    for (index, field) in state.form.fields.iter().enumerate() {
        let Field::Text { suggested_from: Some((source, suggest)), .. } = field else {
            continue;
        };
        if *source != changed {
            continue;
        }
        let suggestion = suggest(&handle_text(GetDlgItem(window, field_id(changed))));
        let current = handle_text(GetDlgItem(window, field_id(index)));
        let previous = std::mem::replace(&mut state.suggestions[index], suggestion);
        if current.is_empty() || current == previous {
            SetDlgItemTextW(window, field_id(index), wide(&state.suggestions[index]).as_ptr());
        }
    }
}

unsafe fn read_fields(window: HWND, form: &mut Form) -> Result<(), (usize, &'static str)> {
    for (index, field) in form.fields.iter_mut().enumerate() {
        let id = field_id(index);
        match field {
            Field::Text { value, required, .. } => {
                *value = handle_text(GetDlgItem(window, id));
                if let Some(message) = required.filter(|_| value.trim().is_empty()) {
                    return Err((index, message));
                }
            }
            Field::Choice { selected, required, .. } => {
                *selected = combo_text(window, id);
                if let Some(message) = required.filter(|_| selected.is_empty()) {
                    return Err((index, message));
                }
            }
            Field::Check { checked, .. } => *checked = is_checked(window, id),
            Field::Checklist { items, required, .. } => {
                for (row, item) in items.iter_mut().enumerate() {
                    item.checked = SendDlgItemMessageW(window, id, LB_GETSEL, row, 0) > 0;
                }
                if let Some(message) = required.filter(|_| !items.iter().any(|item| item.checked)) {
                    return Err((index, message));
                }
            }
            Field::Todo(items) => {
                if let Err(message) = crate::vcs::rebase::validate(items) {
                    return Err((index, message));
                }
            }
            Field::Value { .. } | Field::Note(_) => {}
        }
    }
    Ok(())
}

fn todo_field(form: &mut Form) -> Option<(usize, &mut Vec<TodoItem>)> {
    form.fields.iter_mut().enumerate().find_map(|(index, field)| match field {
        Field::Todo(items) => Some((index, items)),
        _ => None,
    })
}

fn todo_row_text(item: &TodoItem) -> Vec<u16> {
    wide(&format!("{}\t{}", item.action.label(), item.row_label()))
}

unsafe fn selected_todo_row(window: HWND, index: usize) -> Option<usize> {
    usize::try_from(SendDlgItemMessageW(window, field_id(index), LB_GETCURSEL, 0, 0)).ok()
}

unsafe fn show_todo_row(window: HWND, index: usize, items: &[TodoItem]) {
    let Some(row) = selected_todo_row(window, index).filter(|row| *row < items.len()) else {
        return;
    };
    let item = &items[row];
    let action = TODO_ACTIONS.iter().position(|(candidate, ..)| *candidate == item.action).unwrap_or_default();
    SendDlgItemMessageW(window, TODO_ACTION_ID, CB_SETCURSEL, action, 0);
    let reword = item.action == TodoAction::Reword;
    let message = if reword { item.message.replace('\n', "\r\n") } else { String::new() };
    SetDlgItemTextW(window, TODO_MESSAGE_ID, wide(&message).as_ptr());
    EnableWindow(GetDlgItem(window, TODO_MESSAGE_ID), reword as i32);
    EnableWindow(GetDlgItem(window, TODO_UP_ID), (row > 0) as i32);
    EnableWindow(GetDlgItem(window, TODO_DOWN_ID), (row + 1 < items.len()) as i32);
}

unsafe fn refresh_todo_row(window: HWND, index: usize, items: &[TodoItem], row: usize) {
    let list = GetDlgItem(window, field_id(index));
    SendMessageW(list, LB_DELETESTRING, row, 0);
    SendMessageW(list, LB_INSERTSTRING, row, todo_row_text(&items[row]).as_ptr() as isize);
}

unsafe fn move_todo_row(window: HWND, state: &mut FormDialog, from: usize, to: usize) {
    let Some((index, items)) = todo_field(&mut state.form) else {
        return;
    };
    if from >= items.len() || to >= items.len() || from == to {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
    for row in from.min(to)..=from.max(to) {
        refresh_todo_row(window, index, items, row);
    }
    SendDlgItemMessageW(window, field_id(index), LB_SETCURSEL, to, 0);
    show_todo_row(window, index, items);
}

unsafe fn todo_command(window: HWND, state: &mut FormDialog, id: i32, notification: u32) -> bool {
    let Some((index, items)) = todo_field(&mut state.form) else {
        return false;
    };
    let row = selected_todo_row(window, index).filter(|row| *row < items.len());
    match (id, notification, row) {
        (_, LBN_SELCHANGE, _) if id == field_id(index) => show_todo_row(window, index, items),
        (TODO_ACTION_ID, CBN_SELCHANGE, Some(row)) => {
            let choice = SendDlgItemMessageW(window, TODO_ACTION_ID, CB_GETCURSEL, 0, 0);
            let Some((action, ..)) = usize::try_from(choice).ok().and_then(|choice| TODO_ACTIONS.get(choice)) else {
                return true;
            };
            items[row].action = *action;
            refresh_todo_row(window, index, items, row);
            SendDlgItemMessageW(window, field_id(index), LB_SETCURSEL, row, 0);
            show_todo_row(window, index, items);
        }
        (TODO_MESSAGE_ID, EN_CHANGE, Some(row)) if items[row].action == TodoAction::Reword => {
            items[row].message = handle_text(GetDlgItem(window, TODO_MESSAGE_ID)).replace("\r\n", "\n");
        }
        (TODO_UP_ID, BN_CLICKED, Some(row)) if row > 0 => move_todo_row(window, state, row, row - 1),
        (TODO_DOWN_ID, BN_CLICKED, Some(row)) => move_todo_row(window, state, row, row + 1),
        _ => return id == field_id(index) || (TODO_ACTION_ID..=TODO_MESSAGE_ID).contains(&id),
    }
    true
}

unsafe extern "system" fn todo_list_keys(list: HWND, message: u32, parameter: WPARAM, data: LPARAM, _: usize, _: usize) -> LRESULT {
    let dialog = GetParent(list);
    let send = |id: i32, notification: u32| {
        SendMessageW(dialog, WM_COMMAND, (id as u32 | (notification << 16)) as usize, GetDlgItem(dialog, id) as isize);
    };
    match message {
        WM_SYSKEYDOWN if parameter == VK_UP as usize => send(TODO_UP_ID, BN_CLICKED),
        WM_SYSKEYDOWN if parameter == VK_DOWN as usize => send(TODO_DOWN_ID, BN_CLICKED),
        WM_CHAR => {
            let Some(action) = char::from_u32(parameter as u32).and_then(TodoAction::from_key) else {
                return DefSubclassProc(list, message, parameter, data);
            };
            let choice = TODO_ACTIONS.iter().position(|(candidate, ..)| *candidate == action).unwrap_or_default();
            SendDlgItemMessageW(dialog, TODO_ACTION_ID, CB_SETCURSEL, choice, 0);
            send(TODO_ACTION_ID, CBN_SELCHANGE);
        }
        _ => return DefSubclassProc(list, message, parameter, data),
    }
    0
}

fn drag_list_message() -> u32 {
    static MESSAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(wide("commctrl_DragListMsg").as_ptr()) })
}

unsafe fn todo_drag(window: HWND, state: &mut FormDialog, info: &DRAGLISTINFO) -> isize {
    let target = LBItemFromPt(info.hWnd, info.ptCursor, 1);
    match info.uNotification {
        DL_BEGINDRAG => 1,
        DL_DRAGGING => {
            DrawInsert(window, info.hWnd, target);
            if target < 0 { DL_STOPCURSOR as isize } else { DL_MOVECURSOR as isize }
        }
        DL_DROPPED => {
            DrawInsert(window, info.hWnd, -1);
            let Some(from) = todo_field(&mut state.form).and_then(|(index, _)| selected_todo_row(window, index)) else {
                return 0;
            };
            if let Ok(to) = usize::try_from(target) {
                move_todo_row(window, state, from, to);
            }
            0
        }
        _ => {
            DrawInsert(window, info.hWnd, -1);
            0
        }
    }
}

unsafe extern "system" fn form_proc(window: HWND, message: u32, parameter: WPARAM, data: LPARAM) -> isize {
    match message {
        WM_INITDIALOG => {
            dialog::apply(window);
            let state = &*(data as *const FormDialog);
            attach_to_owner(window, state.owner);
            SetWindowLongPtrW(window, GWLP_USERDATA, data);
            for (index, field) in state.form.fields.iter().enumerate() {
                match field {
                    Field::Check { checked, .. } => set_checked(window, field_id(index), *checked),
                    Field::Choice { .. } => fill_choice(window, &state.form, index),
                    Field::Checklist { items, .. } => {
                        for (row, item) in items.iter().enumerate() {
                            SendDlgItemMessageW(window, field_id(index), LB_ADDSTRING, 0, wide(&item.label).as_ptr() as isize);
                            SendDlgItemMessageW(window, field_id(index), LB_SETSEL, item.checked as usize, row as isize);
                        }
                    }
                    Field::Todo(items) => {
                        let list = GetDlgItem(window, field_id(index));
                        for item in items {
                            SendMessageW(list, LB_ADDSTRING, 0, todo_row_text(item).as_ptr() as isize);
                        }
                        for (_, label, _) in TODO_ACTIONS {
                            SendDlgItemMessageW(window, TODO_ACTION_ID, CB_ADDSTRING, 0, wide(label).as_ptr() as isize);
                        }
                        SendMessageW(list, LB_SETCURSEL, 0, 0);
                        show_todo_row(window, index, items);
                        MakeDragList(list);
                        SetWindowSubclass(list, Some(todo_list_keys), 1, 0);
                    }
                    _ => {}
                }
            }
            for index in 0..state.form.fields.len() {
                update_dependents(window, &state.form, index);
            }
            if state.form.confirm.cancel_by_default() {
                SetFocus(GetDlgItem(window, IDCANCEL));
                return 0;
            }
            1
        }
        WM_MEASUREITEM if data != 0 && (*(data as *const MEASUREITEMSTRUCT)).CtlType == ODT_LISTBOX => {
            let mut row = RECT { left: 0, top: 0, right: 0, bottom: CHECKLIST_ROW_HEIGHT as i32 };
            MapDialogRect(window, &mut row);
            (*(data as *mut MEASUREITEMSTRUCT)).itemHeight = row.bottom as u32;
            1
        }
        WM_CLOSE => {
            EndDialog(window, IDCANCEL as isize);
            1
        }
        _ if message == drag_list_message() && data != 0 => {
            let Some(state) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut FormDialog).as_mut() else {
                return 0;
            };
            let result = todo_drag(window, state, &*(data as *const DRAGLISTINFO));
            SetWindowLongPtrW(window, DWLP_MSGRESULT as i32, result);
            1
        }
        WM_COMMAND => {
            let Some(state) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut FormDialog).as_mut() else {
                return 0;
            };
            let id = (parameter & 0xffff) as i32;
            let notification = (parameter >> 16) as u32;
            if todo_command(window, state, id, notification) {
                return 1;
            }
            match id {
                IDOK => match read_fields(window, &mut state.form) {
                    Ok(()) => {
                        state.confirmed = true;
                        EndDialog(window, IDOK as isize);
                    }
                    Err((index, message)) => {
                        alert(window, message);
                        SetFocus(GetDlgItem(window, field_id(index)));
                    }
                },
                IDCANCEL => {
                    EndDialog(window, IDCANCEL as isize);
                }
                _ if id >= FIRST_FIELD_ID && matches!(notification, BN_CLICKED | CBN_SELCHANGE) => {
                    update_dependents(window, &state.form, (id - FIRST_FIELD_ID) as usize);
                }
                _ if id >= FIRST_FIELD_ID && notification == EN_CHANGE => {
                    suggest_values(window, state, (id - FIRST_FIELD_ID) as usize);
                }
                _ => return 0,
            }
            1
        }
        _ => 0,
    }
}

pub(super) fn ask(form: Form, owner: usize) -> Result<Option<PromptAnswer>, String> {
    let template = template(&form);
    let suggestions = vec![String::new(); form.fields.len()];
    let mut state = FormDialog { owner, form, confirmed: false, suggestions };
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            template.as_ptr().cast(),
            null_mut(),
            Some(form_proc),
            &mut state as *mut _ as isize,
        )
    };
    if result == -1 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(state.confirmed.then_some(PromptAnswer::Form(state.form)))
}
