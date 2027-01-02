//! Native Windows dialogs: "Save As" (`IFileSaveDialog`) and choosing a folder (`IFileOpenDialog`). They run on a worker thread with
//! STA COM.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
use windows::core::{HSTRING, PCWSTR};

/// Opens the native Windows Save File dialog pre-filled with `initial_dir` and `default_name`.
/// Returns `None` if the user cancels or if COM / the dialog cannot be shown.
pub fn save_as(initial_dir: Option<&Path>, default_name: &str, ext: &str) -> Option<PathBuf> {
    with_com(|| unsafe { run_dialog(initial_dir, default_name, ext) })
}

/// Opens the native dialog that chooses a folder, starting in `initial_dir` when that is there.
/// Returns `None` as [`save_as`] does.
pub fn pick_folder(initial_dir: Option<&Path>) -> Option<PathBuf> {
    with_com(|| unsafe { run_folder_dialog(initial_dir) })
}

fn with_com<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: STA COM lifecycle is balanced on this worker thread; every pointer passed to Win32 outlives its call.
    unsafe {
        let com_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = f();
        if com_init {
            CoUninitialize();
        }
        result
    }
}

unsafe fn run_folder_dialog(initial_dir: Option<&Path>) -> Option<PathBuf> {
    let dialog: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let opts = unsafe { dialog.GetOptions() }.ok()?;
    unsafe { dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST) }.ok()?;
    unsafe { start_in(&dialog, initial_dir) };
    unsafe { show(&dialog) }
}

unsafe fn start_in(dialog: &IFileDialog, initial_dir: Option<&Path>) {
    if let Some(dir) = initial_dir.filter(|d| d.is_dir()) {
        let dir_w = HSTRING::from(dir.as_os_str());
        if let Ok(folder) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&dir_w, None) } {
            let _ = unsafe { dialog.SetFolder(&folder) };
        }
    }
}

/// Shows the dialog and gives the path that was chosen.
unsafe fn show(dialog: &IFileDialog) -> Option<PathBuf> {
    if let Err(e) = unsafe { dialog.Show(None) } {
        if e.code() != ERROR_CANCELLED.to_hresult() {
            log::warn!("the dialog could not be shown: {e}");
        }
        return None;
    }

    let item = unsafe { dialog.GetResult() }.ok()?;
    let raw = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    let path_str = unsafe { raw.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    path_str.map(PathBuf::from)
}

unsafe fn run_dialog(initial_dir: Option<&Path>, default_name: &str, ext: &str) -> Option<PathBuf> {
    let dialog: IFileSaveDialog = unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;

    if let Ok(opts) = unsafe { dialog.GetOptions() } {
        let _ = unsafe { dialog.SetOptions(opts | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST) };
    }

    unsafe { start_in(&dialog, initial_dir) };

    let name_w = HSTRING::from(default_name);
    let _ = unsafe { dialog.SetFileName(&name_w) };

    let ext_w = HSTRING::from(ext);
    let _ = unsafe { dialog.SetDefaultExtension(&ext_w) };

    let filter_name = HSTRING::from(format!("{} (*.{})", ext.to_ascii_uppercase(), ext));
    let filter_spec = HSTRING::from(format!("*.{ext}"));
    let specs = [COMDLG_FILTERSPEC { pszName: PCWSTR(filter_name.as_ptr()), pszSpec: PCWSTR(filter_spec.as_ptr()) }];
    let _ = unsafe { dialog.SetFileTypes(&specs) };

    unsafe { show(&dialog) }
}
