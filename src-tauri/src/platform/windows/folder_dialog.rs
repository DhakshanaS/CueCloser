//! The Windows "Select folder" dialog.

use std::path::Path;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::HSTRING;

/// Asks for a folder and waits for the answer; `None` when the user cancels. `owner` is the
/// window handle that the dialog stays in front of. Call it on a thread of its own: the dialog
/// needs a single-threaded COM apartment.
pub fn pick_folder(owner: isize, title: &str, start: &Path) -> Result<Option<String>, String> {
    // SAFETY: COM is started and ended on this thread, and `show` releases its objects between.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
            .ok()
            .map_err(|e| format!("Could not open the folder dialog: {e}"))?;
        let picked = show(owner, title, start);
        CoUninitialize();
        picked.map_err(|e| format!("Could not pick a folder: {e}"))
    }
}

/// # Safety
/// COM must be initialized on this thread.
unsafe fn show(owner: isize, title: &str, start: &Path) -> windows::core::Result<Option<String>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        if start.is_dir()
            && let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None)
        {
            let _ = dialog.SetFolder(&item);
        }
        let owner = (owner != 0).then_some(HWND(owner as *mut _));
        match dialog.Show(owner) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0 as *const _));
        Ok(Some(text?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IDCANCEL, IDOK, MESSAGEBOX_RESULT, PostMessageW, WM_COMMAND,
    };

    /// Opens the dialog in `start` and presses `button` as soon as it is there.
    fn press(title: &'static str, button: MESSAGEBOX_RESULT, start: &Path) -> Option<String> {
        let presser = std::thread::spawn(move || {
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(200));
                // SAFETY: only finds and messages the dialog that this test opened.
                unsafe {
                    if let Ok(dialog) = FindWindowW(None, &HSTRING::from(title)) {
                        std::thread::sleep(Duration::from_millis(700));
                        let id = WPARAM(button.0 as usize);
                        let _ = PostMessageW(Some(dialog), WM_COMMAND, id, LPARAM(0));
                        return;
                    }
                }
            }
        });
        let picked = pick_folder(0, title, start).unwrap();
        presser.join().unwrap();
        picked
    }

    #[test]
    #[ignore = "opens a real dialog on the desktop for a moment"]
    fn returns_the_picked_folder_or_none() {
        let start = Path::new(env!("CARGO_MANIFEST_DIR"));
        let picked = press("Folder dialog test 1", IDOK, start).expect("a folder");
        assert_eq!(Path::new(&picked), start);
        assert_eq!(press("Folder dialog test 2", IDCANCEL, start), None);
    }
}
