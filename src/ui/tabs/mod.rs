pub mod installation_panel;
pub mod mods_panel;
pub mod profiles_panel;

use std::path::PathBuf;

#[cfg(windows)]
pub fn pick_file_dialog(title_text: &str, filter_pairs: &str, save_mode: bool) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST,
    };

    let mut file_buf = [0u16; 1024];
    if save_mode {
        let default_name: Vec<u16> = "oxidestrap-config.json\0".encode_utf16().collect();
        let copy_len = default_name.len().min(file_buf.len());
        file_buf[..copy_len].copy_from_slice(&default_name[..copy_len]);
    }
    let filter: Vec<u16> = filter_pairs.encode_utf16().collect();
    let title: Vec<u16> = format!("{}\0", title_text).encode_utf16().collect();
    let def_ext: Vec<u16> = "json\0".encode_utf16().collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = if save_mode {
        OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT
    } else {
        OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
    };
    if save_mode {
        ofn.lpstrDefExt = def_ext.as_ptr();
    }

    let success = unsafe {
        if save_mode {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if success != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let os_str = OsString::from_wide(&file_buf[..len]);
        Some(PathBuf::from(os_str))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn pick_file_dialog(_title_text: &str, _filter_pairs: &str, _save_mode: bool) -> Option<PathBuf> {
    None
}

pub fn pick_png_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Select Custom Mouse Cursor PNG (.png)",
        "PNG Images (*.png)\0*.png\0All Files (*.*)\0*.*\0\0",
        false,
    )
}

pub fn pick_config_open_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Import OxideStrap Settings Profile (.json)",
        "JSON Config Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
        false,
    )
}

pub fn pick_config_save_file() -> Option<PathBuf> {
    pick_file_dialog(
        "Export OxideStrap Settings Profile (.json)",
        "JSON Config Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0",
        true,
    )
}
