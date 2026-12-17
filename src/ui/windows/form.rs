use super::*;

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
    let confirm_left = cancel_left - 6 - BUTTON_WIDTH;
    let button_style = |default: bool| WS_TABSTOP | if default { BS_DEFPUSHBUTTON as u32 } else { BS_PUSHBUTTON as u32 };
    let cancel = form.confirm.cancel_by_default();
    push_item(&mut words, BUTTON_CLASS, form.confirm.label(), IDOK, button_style(!cancel), [confirm_left, top, BUTTON_WIDTH, 16]);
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
            Field::Value { .. } | Field::Note(_) => {}
        }
    }
    Ok(())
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
        WM_COMMAND => {
            let Some(state) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut FormDialog).as_mut() else {
                return 0;
            };
            let id = (parameter & 0xffff) as i32;
            let notification = (parameter >> 16) as u32;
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
