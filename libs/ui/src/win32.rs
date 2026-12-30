//! Generate a DIALOGEX body. Headers, icons and manifests stay with the consumer.
use crate::{Error, Node, Rect, column, split};
use std::{collections::BTreeSet, fmt::Write};

pub type Layout = Node<Control>;

#[derive(Clone, Copy)]
pub enum Widget {
    Label,
    Paragraph,
    Right,
    Button,
    DefaultButton,
    CheckBox,
    Radio,
    TextBox,
    Number,
    ComboBox,
    EditableCombo,
    Report,
    Bitmap,
    List,
    Tree,
    Group,
    Tabs,
}

#[derive(Clone)]
pub struct Control {
    kind: Widget,
    id: u16,
    text: String,
    hidden: bool,
}

fn control(kind: Widget, id: u16, text: &str) -> Control {
    Control {
        kind,
        id,
        text: text.into(),
        hidden: false,
    }
}
/// Zero identifies an anonymous label or group, never an interactive control.
pub fn widget(kind: Widget, id: u16, text: &str) -> Layout {
    use Widget::*;
    let (w, h) = match kind {
        Label | Paragraph | Right => (1, 12),
        Button | DefaultButton => (1, 16),
        CheckBox | Radio => (1, 12),
        TextBox | Number | ComboBox | EditableCombo => (1, 14),
        _ => (1, 1),
    };
    Node::item(control(kind, id, text), w, h)
}
pub fn button(id: u16, text: &str) -> Layout {
    widget(Widget::Button, id, text)
}
pub fn label(id: u16, text: &str) -> Layout {
    widget(Widget::Label, id, text)
}
pub fn field(kind: Widget, id: u16) -> Layout {
    widget(kind, id, "")
}
pub fn group(id: u16, title: &str, body: Layout) -> Layout {
    body.frame(Some(control(Widget::Group, id, title)), [8, 12, 8, 7])
}
/// Tab titles, selection and visibility are set by the dialog owner.
pub fn tabs(id: u16, body: Layout) -> Layout {
    body.frame(Some(control(Widget::Tabs, id, "")), [7, 21, 7, 6])
}
pub fn form<'a>(width: u16, fields: impl IntoIterator<Item = (&'a str, Layout)>) -> Layout {
    column(
        5,
        fields.into_iter().map(|(title, value)| {
            let key = label(0, title).frame(None, [0, 2, 0, 0]);
            split(width, 4, key, value)
        }),
    )
}
impl Layout {
    pub fn hidden(mut self) -> Self {
        fn hide(node: &mut Layout) {
            if let crate::Kind::Item(c) | crate::Kind::Frame(Some(c), _) = &mut node.kind {
                c.hidden = true;
            }
            for child in &mut node.children {
                hide(child);
            }
        }
        hide(&mut self);
        self
    }
}

#[derive(Clone, Copy)]
pub struct Dialog<'a> {
    id: u16,
    title: &'a str,
    width: u16,
    minimize: bool,
    dpi_settings: bool,
    font: &'a str,
    points: u16,
}
impl<'a> Dialog<'a> {
    pub fn new(id: u16, title: &'a str, width: u16) -> Self {
        Self {
            id,
            title,
            width,
            minimize: false,
            dpi_settings: false,
            font: "MS Shell Dlg 2",
            points: 9,
        }
    }
    pub fn font(mut self, name: &'a str, points: u16) -> Self {
        self.font = name;
        self.points = points;
        self
    }
    /// Include local DPI persistence and the optional settings combo.
    pub fn with_dpi_settings(mut self) -> Self {
        self.dpi_settings = true;
        self
    }
    pub fn minimize(mut self) -> Self {
        self.minimize = true;
        self
    }
    pub fn render(self, body: Layout) -> Result<String, Error> {
        self.resource(body, "")
    }

    /// Emit native resources plus a self-contained Win32 adapter for generate.py.
    pub fn emit_resizable(self, body: Layout) -> Result<(), Error> {
        let (rc, rust) = self.resizable(body)?;
        print!("{rc}// --- dialog-layout:resize.rs ---\n{rust}");
        Ok(())
    }

    /// Build a self-contained v1 App dialog inside Cargo's OUT_DIR.
    /// Use from a trusted build script, targeting Windows with rc.exe or windres.
    pub fn compile_app(self, body: Layout) -> Result<(), Error> {
        let (rc, adapter) = self.resizable(body)?;
        compile_resources(&rc, &adapter, None);
        Ok(())
    }

    /// For applications that own their message pump. Include the generated
    /// resize.rs in the caller's own resize module; no v1 adapter is required.
    pub fn compile_window(self, body: Layout, window: WindowResources<'_>) -> Result<(), Error> {
        let (rc, adapter) = self.resizable(body)?;
        compile_resources(&rc, &adapter, Some(window));
        Ok(())
    }

    pub fn resizable(self, mut body: Layout) -> Result<(String, String), Error> {
        let mut next = u16::MAX;
        assign_static_ids(&mut body, &mut next)?;
        let rc = self.resource(body.clone(), " | WS_THICKFRAME | WS_MAXIMIZEBOX")?;
        let (height, base) = body.clone().layout(self.width)?;
        // Sample extra space, not a second DPI: unchanged edges stay anchored.
        let (_, expanded) = body.height(height + 1200).layout(self.width + 1200)?;
        let mut rust = format!(
            "const BASE: [i32; 2] = [{}, {height}];\nconst ITEMS: &[(i32, [i32; 4], [i32; 4])] = &[\n",
            self.width
        );
        for ((item, a), (_, b)) in base.into_iter().zip(expanded) {
            let rect = [a.x, a.y, a.width, a.height];
            let grow = [b.x - a.x, b.y - a.y, b.width - a.width, b.height - a.height];
            let mut size = rect;
            if matches!(item.kind, Widget::ComboBox | Widget::EditableCombo) {
                size[3] = size[3].max(120);
            }
            writeln!(rust, "    ({}, {size:?}, {grow:?}),", item.id).unwrap();
        }
        rust.push_str("];\n");
        if self.dpi_settings {
            rust.push_str(include_str!("dpi.rs"));
            rust.push_str(include_str!("../native/dpi_settings.rs"));
        } else {
            rust.push_str(include_str!("../native/dpi_inherit.rs"));
        }
        rust.push_str(include_str!("../native/resize.rs"));
        Ok((rc, rust))
    }

    fn resource(self, body: Layout, style: &str) -> Result<String, Error> {
        let (height, items) = body.layout(self.width)?;
        if self.id == 0 || self.id == u16::MAX {
            return Err(Error::InvalidId);
        }
        if self.width > 32767 || height > 32767 {
            return Err(Error::Overflow);
        }
        if self.points == 0 || self.font.trim().is_empty() {
            return Err(Error::InvalidText);
        }
        let title = quote(self.title)?;
        let font = quote(self.font)?;
        let extra = if self.minimize {
            " | WS_MINIMIZEBOX"
        } else {
            ""
        };
        let mut output = format!(
            "{} DIALOGEX 0,0,{},{}\nSTYLE DS_SETFONT | DS_CENTER | WS_CAPTION | WS_SYSMENU{extra}{style}\nCAPTION {title}\nFONT {}, {font}\nBEGIN\n",
            self.id, self.width, height, self.points
        );
        let mut ids = BTreeSet::new();
        for (item, rect) in items {
            if item.id != 0 && !ids.insert(item.id) {
                return Err(Error::DuplicateId(item.id));
            }
            writeln!(output, "    {}", item.render(rect)?).unwrap();
        }
        output.push_str("END\n");
        Ok(output)
    }
}

// Anonymous static controls also need a stable address during resize.
fn assign_static_ids(node: &mut Layout, next: &mut u16) -> Result<(), Error> {
    use Widget::*;
    if let crate::Kind::Item(c) | crate::Kind::Frame(Some(c), _) = &mut node.kind
        && c.id == 0
        && matches!(c.kind, Label | Paragraph | Right | Group)
    {
        *next = next.checked_sub(1).ok_or(Error::InvalidId)?;
        c.id = *next;
    }
    for child in &mut node.children {
        assign_static_ids(child, next)?;
    }
    Ok(())
}

fn quote(s: &str) -> Result<String, Error> {
    if s.chars().any(char::is_control) {
        return Err(Error::InvalidText);
    }
    Ok(format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\"\"")
    ))
}

impl Control {
    fn render(self, r: Rect) -> Result<String, Error> {
        use Widget::*;
        let id = match self.id {
            0 if matches!(self.kind, Label | Paragraph | Right | Group) => -1,
            0 | u16::MAX => return Err(Error::InvalidId),
            id => i32::from(id),
        };
        if !self.text.is_empty()
            && matches!(
                self.kind,
                TextBox | Number | ComboBox | EditableCombo | Report | Bitmap | List | Tree | Tabs
            )
        {
            return Err(Error::InvalidText);
        }
        let text = quote(&self.text)?;
        let mut h = r.height;
        let (name, style) = match self.kind {
            Label => ("LTEXT", "SS_NOPREFIX | SS_ENDELLIPSIS"),
            Paragraph => ("LTEXT", "SS_NOPREFIX"),
            Right => ("RTEXT", "SS_NOPREFIX | SS_ENDELLIPSIS"),
            Button => ("PUSHBUTTON", ""),
            DefaultButton => ("DEFPUSHBUTTON", ""),
            CheckBox => ("AUTOCHECKBOX", "WS_TABSTOP"),
            Radio => ("AUTORADIOBUTTON", "WS_TABSTOP"),
            Group => ("GROUPBOX", ""),
            TextBox => ("EDITTEXT", "ES_AUTOHSCROLL | WS_TABSTOP"),
            Number => ("EDITTEXT", "ES_NUMBER | ES_CENTER | WS_TABSTOP"),
            EditableCombo => {
                h = h.max(120);
                (
                    "COMBOBOX",
                    "CBS_DROPDOWN | CBS_AUTOHSCROLL | WS_VSCROLL | WS_TABSTOP",
                )
            }
            Report => (
                "SysListView32",
                "LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER | WS_TABSTOP | WS_BORDER",
            ),
            Bitmap => ("Static", "SS_BITMAP | SS_CENTERIMAGE | WS_BORDER"),
            ComboBox => {
                // RC height includes the expanded drop-down, not just the closed row.
                h = h.max(120);
                ("COMBOBOX", "CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP")
            }
            List => (
                "LISTBOX",
                "NOT LBS_SORT | LBS_NOINTEGRALHEIGHT | WS_TABSTOP | WS_VSCROLL | WS_BORDER",
            ),
            Tree => (
                "SysTreeView32",
                "TVS_HASBUTTONS | TVS_HASLINES | TVS_LINESATROOT | TVS_SHOWSELALWAYS | TVS_DISABLEDRAGDROP | WS_BORDER | WS_TABSTOP",
            ),
            Tabs => ("SysTabControl32", "WS_TABSTOP | WS_CLIPSIBLINGS"),
        };
        let mut flags = style.to_owned();
        if self.hidden {
            if !flags.is_empty() {
                flags.push_str(" | ");
            }
            flags.push_str("NOT WS_VISIBLE");
        }
        let coords = format!("{}, {}, {}, {h}", r.x, r.y, r.width);
        if matches!(self.kind, Tree | Tabs | Report | Bitmap) {
            return Ok(format!("CONTROL \"\", {id}, \"{name}\", {flags}, {coords}"));
        }
        let prefix = match self.kind {
            TextBox | Number | ComboBox | EditableCombo | List => String::new(),
            _ => format!("{text}, "),
        };
        let tail = if flags.is_empty() {
            String::new()
        } else {
            format!(", {flags}")
        };
        Ok(format!("{name} {prefix}{id}, {coords}{tail}"))
    }
}

/// Resource identifiers: icon 1, manifest 2. Extra dialogs come from Dialog::render.
pub struct WindowResources<'a> {
    pub icon: &'a [u8],
    pub assembly: &'a str,
    pub version: [u16; 4],
    pub per_monitor: bool,
    pub extra_dialogs: &'a str,
}

fn compile_resources(layout: &str, adapter: &str, window: Option<WindowResources<'_>>) {
    use std::{env, fs, path::PathBuf, process::Command};
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("run from a Cargo build script"));
    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let object = out.join(if msvc { "dialog.res" } else { "dialog.o" });
    let mut rc =
        String::from("#include <windows.h>\n#include <commctrl.h>\n2 24 \"dialog.manifest\"\n");
    let (assembly, [a, b, c, d], dpi) = if let Some(w) = window {
        assert!(
            !w.assembly.is_empty()
                && w.assembly
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        );
        fs::write(out.join("window.ico"), w.icon).expect("write window icon");
        rc.push_str("1 ICON \"window.ico\"\n");
        rc.push_str(w.extra_dialogs);
        fs::write(out.join("resize.rs"), adapter).unwrap();
        (w.assembly, w.version, w.per_monitor)
    } else {
        let code = include_str!("../native/dialog.rs");
        fs::write(
            out.join("dialog.rs"),
            format!("mod resize {{\n{adapter}\n}}\n{code}"),
        )
        .unwrap();
        ("PlugHelm.NativeDialog", [0, 2, 0, 0], false)
    };
    let dpi = if dpi {
        r#"<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings></application>"#
    } else {
        ""
    };
    let manifest = format!(
        include_str!("../native/dialog.manifest"),
        assembly = assembly,
        a = a,
        b = b,
        c = c,
        d = d,
        dpi = dpi
    );
    rc.push_str(layout);
    fs::write(out.join("dialog.manifest"), manifest).unwrap();
    fs::write(out.join("dialog.rc"), rc).unwrap();
    println!("cargo:rerun-if-env-changed=WINDRES");
    let mut compiler = if msvc {
        let mut cmd = Command::new("rc.exe");
        cmd.args(["/nologo", "/c65001", "/fo", "dialog.res", "dialog.rc"]);
        cmd
    } else {
        let mut cmd = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        cmd.args(["-c", "65001", "-O", "coff", "dialog.rc", "dialog.o"]);
        cmd
    };
    let status = compiler
        .current_dir(out)
        .status()
        .expect("Windows resource compiler");
    assert!(
        status.success(),
        "failed to compile dialog resources: {status}"
    );
    println!("cargo:rustc-link-arg={}", object.display());
}
