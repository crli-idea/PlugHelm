use super::*;
use windows_sys::Win32::{
    System::Com::*,
    UI::{Controls::Dialogs::*, Shell::*},
};

pub fn pick(owner: HWND, directory: bool) -> Option<String> {
    unsafe {
        let mut path = [0; 260];
        if directory {
            let init = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
            let folder = SHBrowseForFolderW(&BROWSEINFOW {
                hwndOwner: owner,
                lpszTitle: w!("选择目录"),
                ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
                ..Default::default()
            });
            let found = !folder.is_null() && SHGetPathFromIDListW(folder, path.as_mut_ptr()) != 0;
            CoTaskMemFree(folder.cast());
            if init >= 0 {
                CoUninitialize()
            }
            if !found {
                return None;
            }
        } else {
            let mut dialog = OPENFILENAMEW {
                lStructSize: size_of::<OPENFILENAMEW>() as u32,
                hwndOwner: owner,
                lpstrFile: path.as_mut_ptr(),
                nMaxFile: path.len() as u32,
                Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
                ..Default::default()
            };
            if GetOpenFileNameW(&mut dialog) == 0 {
                return None;
            }
        }
        Some(String::from_utf16_lossy(&path[..path.iter().position(|v| *v == 0)?]))
    }
}

impl Window {
    /// Logical units, equal columns, caller-provided height. A single column is a vertical stack.
    pub fn grid(&self, ids: &[u16], columns: usize, rect: [i32; 4], gap: i32) {
        let [x, y, width, height] = rect;
        let cols = columns.max(1);
        let pitch = (width + gap) / cols as i32;
        for (i, id) in ids.iter().enumerate() {
            self.place(
                *id,
                x + (i % cols) as i32 * pitch,
                y + (i / cols) as i32 * (height + gap),
                pitch - gap,
                height,
            )
        }
    }
    pub fn toolbar(&self, base: u16, labels: &[&str]) {
        for (i, title) in labels.iter().enumerate() {
            self.button(base + i as u16, title);
        }
    }
    pub fn progress(&self, id: u16) -> HWND {
        self.add(id, "msctls_progress32", "", 0)
    }
    pub fn radio(&self, id: u16, label: &str, first: bool) -> HWND {
        self.add(
            id,
            "BUTTON",
            label,
            BS_AUTORADIOBUTTON as u32 | WS_TABSTOP | if first { WS_GROUP } else { 0 },
        )
    }
    pub fn tabs(&self, id: u16, titles: &[&str]) -> HWND {
        let tab = self.add(id, "SysTabControl32", "", WS_TABSTOP);
        for (i, title) in titles.iter().enumerate() {
            let mut s = wide(title);
            let item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: s.as_mut_ptr(),
                ..Default::default()
            };
            unsafe {
                SendMessageW(tab, TCM_INSERTITEMW, i, &item as *const _ as isize);
            }
        }
        tab
    }
    pub fn table(&self, id: u16, columns: &[(&str, i32)]) -> HWND {
        let h = self.add(
            id,
            "SysListView32",
            "",
            WS_TABSTOP | WS_BORDER | LVS_REPORT | LVS_SINGLESEL,
        );
        for (i, (label, width)) in columns.iter().enumerate() {
            let mut name = wide(label);
            let col = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH,
                pszText: name.as_mut_ptr(),
                cx: self.scale(*width),
                ..Default::default()
            };
            unsafe {
                SendMessageW(h, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
            }
        }
        h
    }
    pub fn row(&self, id: u16, index: i32, values: &[&str]) {
        for (col, s) in values.iter().enumerate() {
            let mut name = wide(s);
            let item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: index,
                iSubItem: col as i32,
                pszText: name.as_mut_ptr(),
                ..Default::default()
            };
            unsafe {
                SendMessageW(
                    self.get(id),
                    if col == 0 { LVM_INSERTITEMW } else { LVM_SETITEMW },
                    0,
                    &item as *const _ as isize,
                );
            }
        }
    }
}
