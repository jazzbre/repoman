use super::*;
use crate::ssh::{Answer, Secret, Unlock};

pub(super) struct UnlockDialog {
    request: Unlock,
    font: HFONT,
}

impl Drop for UnlockDialog {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.font);
        }
    }
}

unsafe extern "system" fn unlock_dialog(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            SetWindowLongPtrW(window, GWLP_USERDATA, data);
            let request = &(*(data as *const UnlockDialog)).request;
            dialog::apply(window);
            let repository = request
                .repository
                .file_name()
                .unwrap_or(request.repository.as_os_str());
            SetWindowTextW(
                window,
                wide(&format!(
                    "Unlock SSH key — {}",
                    repository.to_string_lossy()
                ))
                .as_ptr(),
            );
            SetDlgItemTextW(window, 303, wide(&request.key.to_string_lossy()).as_ptr());
            if !request.message.is_empty() {
                SetDlgItemTextW(window, 307, wide(&request.message).as_ptr());
            }
            if request.remember {
                CheckDlgButton(window, 305, BST_CHECKED);
            }
            SendDlgItemMessageW(window, 301, EM_SETLIMITTEXT, 2048, 0);
            1
        }
        WM_COMMAND if (parameter & 0xffff) as i32 == IDOK => {
            let request =
                &(*(GetWindowLongPtrW(window, GWLP_USERDATA) as *const UnlockDialog)).request;
            let edit = GetDlgItem(window, 301);
            let mut buffer = vec![0; GetWindowTextLengthW(edit) as usize + 1];
            let length = GetWindowTextW(edit, buffer.as_mut_ptr(), buffer.len() as i32) as usize;
            let text = String::from_utf16(&buffer[..length]);
            crate::ssh::wipe(&mut buffer);
            if let Ok(text) = text {
                if !text.is_empty() {
                    let _ = request.answer.send(Answer {
                        secret: Secret(text.into_bytes()),
                        remember: IsDlgButtonChecked(window, 305) == BST_CHECKED,
                    });
                    DestroyWindow(window);
                }
            }
            1
        }
        WM_CLOSE => {
            DestroyWindow(window);
            1
        }
        WM_COMMAND if (parameter & 0xffff) as i32 == IDCANCEL => {
            DestroyWindow(window);
            1
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            queue(GetWindow(window, GW_OWNER), Event::Wake);
            0
        }
        _ => 0,
    }
}

impl Window {
    pub fn show_unlock(&mut self, request: Unlock) -> Result<(), String> {
        let dialog = Box::new(UnlockDialog {
            request,
            font: fonts::dialog_font(&self.appearance.interface_font),
        });
        unsafe {
            let previous = dialog::DIALOG_FONT.replace(dialog.font);
            let window = CreateDialogParamW(
                GetModuleHandleW(null()),
                125 as *const u16,
                self.handle,
                Some(unlock_dialog),
                (&*dialog as *const UnlockDialog) as isize,
            );
            dialog::DIALOG_FONT.set(previous);
            if window.is_null() {
                return Err(format!(
                    "Could not open the SSH passphrase prompt: {}",
                    std::io::Error::last_os_error()
                ));
            }
            self.unlock_dialogs.push((window, dialog));
            ShowWindow(window, SW_SHOW);
            SetForegroundWindow(window);
        }
        Ok(())
    }

    pub fn unlocking_repositories(&mut self) -> impl Iterator<Item = &std::path::Path> {
        self.unlock_dialogs.retain(|(window, dialog)| unsafe {
            GetWindowLongPtrW(*window, GWLP_USERDATA) == (&**dialog as *const UnlockDialog) as isize
        });
        self.unlock_dialogs
            .iter()
            .map(|(_, dialog)| dialog.request.repository.as_path())
    }

    pub fn cancel_unlocks(&mut self) {
        for (window, dialog) in self.unlock_dialogs.drain(..) {
            unsafe {
                if GetWindowLongPtrW(window, GWLP_USERDATA)
                    == (&*dialog as *const UnlockDialog) as isize
                {
                    DestroyWindow(window);
                }
            }
        }
    }

    pub(super) unsafe fn route_unlock_message(&self, message: &MSG) -> bool {
        for &(window, _) in &self.unlock_dialogs {
            if message.hwnd == window || IsChild(window, message.hwnd) != 0 {
                if IsDialogMessageW(window, message) == 0 {
                    TranslateMessage(message);
                    DispatchMessageW(message);
                }
                return true;
            }
        }
        false
    }
}
