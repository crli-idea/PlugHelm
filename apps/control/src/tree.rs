use crate::session::Trail;
use crate::{CHOOSE, OPEN_SETTINGS};
use std::collections::BTreeMap;
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
};

pub unsafe fn notify(h: HWND, l: isize) {
    unsafe {
        let n = &*(l as *const NMHDR);
        if n.hwndFrom != GetDlgItem(h, 10) {
            return;
        }
        match n.code {
            TVN_SELCHANGEDA | TVN_SELCHANGEDW => {
                PostMessageW(h, CHOOSE, 10, 0);
            }
            NM_RETURN => {
                PostMessageW(h, CHOOSE, OPEN_SETTINGS, Tree::new(n.hwndFrom).current());
            }
            _ => {}
        }
    }
}

// Use this click's coordinates rather than the global cursor or a stale selection.
unsafe extern "system" fn clicks(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if m == WM_LBUTTONDBLCLK {
            let mut hit = TVHITTESTINFO {
                pt: POINT {
                    x: l as i16 as i32,
                    y: (l >> 16) as i16 as i32,
                },
                ..Default::default()
            };
            SendMessageW(h, TVM_HITTEST, 0, &mut hit as *mut _ as isize);
            if hit.hItem != 0 && hit.flags & TVHT_ONITEMLABEL != 0 {
                PostMessageW(GetParent(h), CHOOSE, OPEN_SETTINGS, hit.hItem);
            }
        } else if m == WM_NCDESTROY {
            RemoveWindowSubclass(h, Some(clicks), id);
        }
        DefSubclassProc(h, m, w, l)
    }
}

pub struct Tree {
    h: HWND,
    apps: BTreeMap<isize, usize>,
    groups: BTreeMap<Trail, isize>,
}
impl Tree {
    pub fn attach(h: HWND) -> Self {
        unsafe {
            SendMessageW(
                h,
                TVM_SETEXTENDEDSTYLE,
                TVS_EX_DOUBLEBUFFER as usize,
                TVS_EX_DOUBLEBUFFER as isize,
            );
            assert_ne!(SetWindowSubclass(h, Some(clicks), 1, 0), 0);
        }
        Self::new(h)
    }
    fn new(h: HWND) -> Self {
        Self {
            h,
            apps: BTreeMap::new(),
            groups: BTreeMap::new(),
        }
    }
    fn send(&self, msg: u32, w: usize, l: isize) -> isize {
        unsafe { SendMessageW(self.h, msg, w, l) }
    }
    pub fn current(&self) -> isize {
        self.send(TVM_GETNEXTITEM, TVGN_CARET as usize, 0)
    }
    pub fn selected(&self) -> Option<usize> {
        self.apps.get(&self.current()).copied()
    }
    pub fn group(&self) -> Option<&Trail> {
        let item = self.current();
        self.groups
            .iter()
            .find(|(_, h)| **h == item)
            .map(|(p, _)| p)
    }
    fn insert(&self, parent: isize, label: &str) -> isize {
        let mut text: Vec<u16> = label.encode_utf16().chain([0]).collect();
        let mut ins = TVINSERTSTRUCTW {
            hParent: parent,
            hInsertAfter: TVI_LAST,
            Anonymous: TVINSERTSTRUCTW_0 {
                item: TVITEMW {
                    mask: TVIF_TEXT,
                    pszText: text.as_mut_ptr(),
                    ..Default::default()
                },
            },
        };
        self.send(TVM_INSERTITEMW, 0, &mut ins as *mut _ as isize)
    }
    pub fn rebuild<'a>(&mut self, rows: impl Iterator<Item = (&'a str, Trail)>, select: usize) {
        let collapsed: Vec<_> = self
            .groups
            .iter()
            .filter(|(_, h)| {
                self.send(TVM_GETITEMSTATE, **h as usize, TVIS_EXPANDED as isize)
                    & TVIS_EXPANDED as isize
                    == 0
            })
            .map(|(p, _)| p.clone())
            .collect();
        let old = self.group().cloned();
        self.send(TVM_DELETEITEM, 0, TVI_ROOT);
        self.apps.clear();
        self.groups.clear();
        let mut chosen = 0;
        for (index, (name, path)) in rows.enumerate() {
            let mut parent = TVI_ROOT;
            for (i, (_, label)) in path.iter().enumerate() {
                let prefix = &path[..=i];
                parent = match self.groups.get(prefix) {
                    Some(item) => *item,
                    None => {
                        let item = self.insert(parent, label);
                        self.groups.insert(prefix.to_vec(), item);
                        item
                    }
                }
            }
            let item = self.insert(parent, name);
            if item != 0 {
                self.apps.insert(item, index);
            }
            if index == select {
                chosen = item
            }
        }
        for (path, h) in &self.groups {
            if !collapsed.contains(path) {
                self.send(TVM_EXPAND, TVE_EXPAND as usize, *h);
            }
        }
        if let Some(item) = old.and_then(|key| self.groups.get(&key)) {
            chosen = *item;
        }
        self.send(TVM_SELECTITEM, TVGN_CARET as usize, chosen);
    }
}
