use crate::window_thread::wide;
use crate::{CHOOSE, OPEN_SETTINGS};
use logic::session::Trail;
use std::collections::BTreeMap;
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
};

/// 把树的选择通知转换为管理窗口事件。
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
                let selected = SendMessageW(n.hwndFrom, TVM_GETNEXTITEM, TVGN_CARET as usize, 0);
                PostMessageW(h, CHOOSE, OPEN_SETTINGS, selected);
            }
            _ => {}
        }
    }
}

/// 根据本次点击的坐标识别目标，避免双击操作落在旧选中项上。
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
                pt: crate::window_thread::mouse_point(l as usize),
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
    /// 为现有树控件启用双缓冲并安装鼠标处理。
    pub fn attach(h: HWND) -> Self {
        unsafe {
            let style = TVS_EX_DOUBLEBUFFER;
            SendMessageW(h, TVM_SETEXTENDEDSTYLE, style as usize, style as isize);
            assert_ne!(SetWindowSubclass(h, Some(clicks), 1, 0), 0);
        }
        Self {
            h,
            apps: BTreeMap::new(),
            groups: BTreeMap::new(),
        }
    }
    /// 向本树控件同步发送原生消息。
    fn send(&self, msg: u32, w: usize, l: isize) -> isize {
        unsafe { SendMessageW(self.h, msg, w, l) }
    }
    /// 读取当前焦点所在的树节点句柄。
    pub fn current(&self) -> isize {
        self.send(TVM_GETNEXTITEM, TVGN_CARET as usize, 0)
    }
    /// 将当前应用节点映射为清单下标，分组节点没有下标。
    pub fn selected(&self) -> Option<usize> {
        self.apps.get(&self.current()).copied()
    }
    /// 取得当前分组的完整路径，区分不同父级下的同名组。
    pub fn group(&self) -> Option<&Trail> {
        let item = self.current();
        self.groups
            .iter()
            .find(|(_, h)| **h == item)
            .map(|(p, _)| p)
    }
    /// 在指定父节点下插入一行并返回节点句柄。
    fn insert(&self, parent: isize, label: &str) -> isize {
        let mut text = wide(label);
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
    /// 按分组路径重建树，保留折叠状态并恢复指定应用的选择。
    pub fn rebuild<'a>(&mut self, rows: impl Iterator<Item = (&'a str, &'a Trail)>, select: usize) {
        let mut collapsed = std::collections::BTreeSet::new();
        for (path, &h) in &self.groups {
            let flag = TVIS_EXPANDED as isize;
            if self.send(TVM_GETITEMSTATE, h as usize, flag) & flag == 0 {
                collapsed.insert(path.clone());
            }
        }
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
