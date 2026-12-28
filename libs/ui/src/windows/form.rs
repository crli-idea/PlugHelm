use super::*;
use crate::Form;
pub struct Fields {
    pub schema: Form,
    base: u16,
}
impl Fields {
    pub fn new(win: &Window, base: u16, schema: Form, values: &serde_json::Value) -> Self {
        for (i, f) in schema.fields.iter().enumerate() {
            let id = base + 2 * i as u16;
            let v = &values[&f.key];
            let s = v
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() });
            if matches!(f.kind.as_str(), "directory" | "file") {
                win.button(base + 128 + i as u16, "…");
            }
            win.label(id, &format!("{} {}", f.label, f.unit.as_deref().unwrap_or("")));
            unsafe {
                match f.kind.as_str() {
                    "bool" => {
                        let h = win.add(id + 1, "BUTTON", "", WS_TABSTOP | BS_AUTOCHECKBOX as u32);
                        SendMessageW(h, BM_SETCHECK, (v == true) as usize, 0);
                    }
                    "select" => {
                        let h = win.add(id + 1, "COMBOBOX", "", WS_TABSTOP | CBS_DROPDOWNLIST as u32);
                        for (i, c) in f.choices.iter().enumerate() {
                            SendMessageW(h, CB_ADDSTRING, 0, wide(c).as_ptr() as isize);
                            if c == &s {
                                SendMessageW(h, CB_SETCURSEL, i, 0);
                            }
                        }
                    }
                    _ => {
                        win.add(id + 1, "EDIT", &s, WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32);
                    }
                }
            }
        }
        Self { schema, base }
    }
    pub fn layout(&self, win: &Window, x: i32, y: i32, width: i32) {
        for (i, f) in self.schema.fields.iter().enumerate() {
            let id = self.base + 2 * i as u16;
            let top = y + 34 * i as i32;
            win.place(id, x, top + 3, 122, 24);
            let browse = matches!(f.kind.as_str(), "directory" | "file");
            if browse {
                win.place(self.base + 128 + i as u16, x + width - 34, top, 34, 25)
            }
            win.place(
                id + 1,
                x + 125,
                top,
                width - 125 - if browse { 38 } else { 0 },
                if f.kind == "select" { 180 } else { 25 },
            );
        }
    }
    pub fn patch(&self, win: &Window) -> Result<serde_json::Value, String> {
        let mut patch = serde_json::json!({});
        for (i, f) in self.schema.fields.iter().enumerate() {
            let h = win.get(self.base + 1 + 2 * i as u16);
            let s = if f.kind == "bool" {
                (unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) } == 1).to_string()
            } else {
                read(h)
            };
            patch[&f.key] = f.parse(&s)?;
        }
        Ok(patch)
    }
    pub fn browse(&self, win: &Window, id: u16) {
        let Some(n) = id.checked_sub(self.base + 128) else {
            return;
        };
        if let Some(f) = self.schema.fields.get(n as usize)
            && matches!(f.kind.as_str(), "file" | "directory")
            && let Some(path) = widgets::pick(win.hwnd, f.kind == "directory")
        {
            text(win.get(self.base + 2 * n + 1), &path);
        }
    }
    pub fn remove(self, win: &Window) {
        for i in 0..self.schema.fields.len() as u16 {
            let h = win.get(self.base + 128 + i);
            if !h.is_null() {
                unsafe {
                    DestroyWindow(h);
                }
            }
        }
        for id in self.base..self.base + self.schema.fields.len() as u16 * 2 {
            unsafe {
                DestroyWindow(win.get(id));
            }
        }
    }
}
