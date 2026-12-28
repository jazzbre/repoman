use super::*;
use crate::settings::FontChoice;
use crate::vcs::{rebase, RemoteCheckout, SVN_DEPTHS};

fn field_description(field: &Field) -> Value {
    match field {
        Field::Text {
            label,
            value,
            lines,
            required,
            suggested_from,
        } => json!([
            "text",
            label,
            value,
            lines,
            required,
            suggested_from.map(|(index, _)| index)
        ]),
        Field::Value { label, value } => json!(["value", label, value]),
        Field::Note(text) => json!(["note", "", text]),
        Field::Check {
            label,
            checked,
            enabled_by,
        } => json!(["check", label, checked, enabled_by]),
        Field::Choice {
            label,
            options,
            selected,
            filtered_by,
            required,
        } => json!(["choice", label, selected, options, required, filtered_by]),
        Field::Checklist { label, items, required } => json!([
            "list",
            label,
            items.iter().map(|item| (&item.label, item.checked)).collect::<Vec<_>>(),
            null,
            required
        ]),
        Field::Todo(items) => json!([
            "todo",
            "Rebase order",
            items
                .iter()
                .map(|item| (item.row_label(), item.action.label(), &item.message))
                .collect::<Vec<_>>(),
            rebase::TODO_ACTIONS.map(|(_, label, _)| label),
            rebase::TODO_ACTIONS.map(|(_, _, shortcut)| shortcut)
        ]),
    }
}
fn read_form(form: &mut Form, answer: &Value) -> Outcome<()> {
    for (index, field) in form.fields.iter_mut().enumerate() {
        let result = &answer[index];
        match field {
            Field::Text { value, required, .. }
            | Field::Choice {
                selected: value,
                required,
                ..
            } => {
                *value = result.as_str().ok_or("Missing field")?.into();
                if let Some(message) = required.filter(|_| value.trim().is_empty()) {
                    return Err(message.into());
                }
            }
            Field::Check { checked, .. } => *checked = result.as_bool().unwrap_or_default(),
            Field::Checklist { items, required, .. } => {
                for (row, item) in items.iter_mut().enumerate() {
                    item.checked = result[row] == true;
                }
                if let Some(message) = required.filter(|_| !items.iter().any(|item| item.checked)) {
                    return Err(message.into());
                }
            }
            Field::Todo(items) => {
                let choices: Vec<(usize, String, String)> =
                    serde_json::from_value(result.clone()).map_err(|error| error.to_string())?;
                let mut plan = Vec::new();
                for (row, action, message) in choices {
                    let mut item = items.get(row).ok_or("Unknown commit")?.clone();
                    item.action = rebase::TODO_ACTIONS
                        .iter()
                        .find(|(_, label, _)| *label == action)
                        .ok_or("Invalid rebase action")?
                        .0;
                    item.message = message;
                    plan.push(item);
                }
                rebase::validate(&plan)?;
                *items = plan;
            }
            Field::Note(_) | Field::Value { .. } => {}
        }
    }
    Ok(())
}
pub fn ask(prompt: Prompt, _appearance: Appearance, _owner: usize) -> Outcome<Option<PromptAnswer>> {
    let response = match prompt {
        Prompt::Form(mut form) => {
            let mut error = String::new();
            loop {
                let fields: Vec<_> = form.fields.iter().map(field_description).collect();
                let answer = request(json!([
                    "dialog",
                    form.title,
                    form.intro,
                    form.confirm.label(),
                    form.confirm.cancel_by_default(),
                    fields,
                    error
                ]));
                if answer.is_null() {
                    return Ok(None);
                }
                match read_form(&mut form, &answer) {
                    Ok(()) => return Ok(Some(PromptAnswer::Form(form))),
                    Err(message) => error = message,
                }
            }
        }
        Prompt::RemoteCheckout { workspace, defaults } => {
            let mut fields = json!([
                ["choice", "Provider", defaults.kind.name(), ["Git", "SVN"]],
                ["text", "Repository URL", "", 1, "Enter a URL."],
                ["folder", "Parent folder", defaults.parent],
                ["text", "New folder", "", 1, null, 1],
                ["text", "Git depth", defaults.git_depth_text(), 1],
                [
                    "choice",
                    "SVN depth",
                    SVN_DEPTHS[defaults.svn_depth].0,
                    SVN_DEPTHS.map(|(label, _)| label)
                ]
            ]);
            let mut error = String::new();
            loop {
                let values = request(json!([
                    "dialog",
                    "Add from URL",
                    workspace,
                    "Download",
                    false,
                    fields,
                    error
                ]));
                if values.is_null() {
                    return Ok(None);
                }
                let text = |index: usize| values[index].as_str().unwrap_or_default();
                let kind = if text(0) == "Git" {
                    ProviderKind::Git
                }
                else {
                    ProviderKind::Svn
                };
                let suggested = RemoteCheckout::suggested_folder(text(1));
                let folder = if text(3).is_empty() { &suggested } else { text(3) };
                match RemoteCheckout::from_fields(
                    kind,
                    text(1),
                    text(2),
                    folder,
                    text(if kind == ProviderKind::Git { 4 } else { 5 }),
                ) {
                    Ok(checkout) => return Ok(Some(PromptAnswer::RemoteCheckout(checkout))),
                    Err(message) => {
                        error = message.into();
                        for index in 0..6 {
                            fields[index][2] = values[index].clone();
                        }
                    }
                }
            }
        }
        Prompt::Folder => request(json!(["panel", "folder"])),
        Prompt::OpenPatch => request(json!(["panel", "open"])),
        Prompt::SavePatch { name } => request(json!(["panel", "save", name])),
        Prompt::Details { title, text } => request(json!(["details", title, text])),
        Prompt::Confirm(text) => request(json!(["dialog", "repoman", text, "Continue", true, []])),
        Prompt::ReviewFiles {
            title,
            description,
            files,
            indices,
        } => {
            let paths = indices
                .iter()
                .map(|&index| files.status.changes[index].path.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            request(json!([
                "dialog",
                title,
                description,
                "Continue",
                true,
                [["value", "", paths]]
            ]))
        }
        Prompt::ForgetPassphrase(keys) => {
            if keys.is_empty() {
                return Err("No SSH passphrases are saved.".into());
            }
            request(json!([
                "dialog",
                "Forget Passphrase",
                "Remove the saved passphrase from Keychain?",
                "Forget",
                true,
                [["choice", "Key", keys[0], keys]]
            ]))
        }
        Prompt::Input {
            title,
            description,
            initial,
        } => {
            let kind = if title.contains("SSH") { "keys" } else { "text" };
            request(json!([
                "dialog",
                title,
                description.unwrap_or_default(),
                "OK",
                false,
                [[kind, "", initial, if kind == "keys" { 8 } else { 1 }]]
            ]))
        }
    };
    Ok((!response.is_null()).then(|| {
        PromptAnswer::Text(
            response
                .as_str()
                .or_else(|| response[0].as_str())
                .unwrap_or_default()
                .into(),
        )
    }))
}
pub fn choose_font(id: i32, appearance: Appearance) -> Outcome<Option<FontChoice>> {
    let (font, maximum) = if id == DIFF_FONT {
        (appearance.diff_font, FontChoice::MAX_DIFF_POINTS)
    }
    else {
        (appearance.interface_font, FontChoice::MAX_INTERFACE_POINTS)
    };
    let answer = request(json!([
        "dialog",
        "Choose Font",
        "",
        "Apply",
        false,
        [
            ["font", "Family", font.family],
            ["text", "Size", font.points.to_string(), 1]
        ]
    ]));
    if answer.is_null() {
        return Ok(None);
    }
    let points = answer[1]
        .as_str()
        .and_then(|value| value.parse().ok())
        .filter(|value| (FontChoice::MIN_POINTS..=maximum).contains(value))
        .ok_or_else(|| format!("Enter a font size from {} to {maximum}.", FontChoice::MIN_POINTS))?;
    Ok(Some(FontChoice {
        family: answer[0].as_str().unwrap_or_default().into(),
        points,
    }))
}

#[no_mangle]
unsafe extern "C" fn repoman_suggest(source: *const c_char, worktree: bool) -> *mut c_char {
    let source = CStr::from_ptr(source).to_string_lossy();
    let value = if worktree {
        crate::vcs::worktrees::suggested_folder(&source)
    }
    else {
        RemoteCheckout::suggested_folder(&source)
    };
    CString::new(value).unwrap().into_raw()
}
#[no_mangle]
unsafe extern "C" fn repoman_release_suggestion(result: *mut c_char) {
    drop(CString::from_raw(result));
}
