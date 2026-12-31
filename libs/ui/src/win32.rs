//! Generate a DIALOGEX body. Headers, icons and manifests stay with the consumer.
use crate::{Error, Node, Rect, column, row, spacer, split};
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

/// 创建带类型、标识及初始文字的原生控件描述。
fn control(kind: Widget, id: u16, text: &str) -> Control {
    Control {
        kind,
        id,
        text: text.into(),
        hidden: false,
    }
}
/// 按控件类型设置默认行高；零标识只用于无需交互的静态控件。
pub fn widget(kind: Widget, id: u16, text: &str) -> Layout {
    use Widget::*;
    let height = match kind {
        Label | Paragraph | Right | CheckBox | Radio => 12,
        Button | DefaultButton => 16,
        TextBox | Number | ComboBox | EditableCombo => 14,
        _ => 1,
    };
    Node::item(control(kind, id, text), 1, height)
}
/// 创建带命令编号的按钮。
pub fn button(id: u16, text: &str) -> Layout {
    widget(Widget::Button, id, text)
}
/// 排列重置、确定和取消按钮，后两者使用标准对话框命令。
pub fn form_buttons(reset: u16, labels: [&str; 3]) -> Layout {
    let [reset_text, accept, cancel] = labels;
    row(
        5,
        [
            button(reset, reset_text).width(56),
            spacer(),
            widget(Widget::DefaultButton, 1, accept).width(49),
            button(2, cancel).width(49),
        ],
    )
}
/// 创建显示静态文字的标签。
pub fn label(id: u16, text: &str) -> Layout {
    widget(Widget::Label, id, text)
}
/// 创建初始文字为空、由运行时填充的控件。
pub fn field(kind: Widget, id: u16) -> Layout {
    widget(kind, id, "")
}
/// 在内容外绘制带标题的分组框并预留内边距。
pub fn group(id: u16, title: &str, body: Layout) -> Layout {
    body.frame(Some(control(Widget::Group, id, title)), [8, 12, 8, 7])
}
/// 为页签标题和内容留出空间，页签选择及显示由窗口管理。
pub fn tabs(id: u16, body: Layout) -> Layout {
    body.frame(Some(control(Widget::Tabs, id, "")), [7, 21, 7, 6])
}
/// 将一组标题和控件按统一标签宽度排成表单。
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
    /// 将整个布局子树标记为初始隐藏。
    pub fn hidden(mut self) -> Self {
        self.controls(&mut |c| c.hidden = true);
        self
    }

    /// 按布局顺序访问所有控件，外框与叶子使用同一套遍历规则。
    fn controls(&mut self, visit: &mut impl FnMut(&mut Control)) {
        if let crate::Kind::Item(c) | crate::Kind::Frame(Some(c), _) = &mut self.kind {
            visit(c);
        }
        for child in &mut self.children {
            child.controls(visit);
        }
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
    /// 用资源编号、标题和宽度建立对话框描述。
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
    /// 指定对话框的字体及字号。
    pub fn font(mut self, name: &'a str, points: u16) -> Self {
        self.font = name;
        self.points = points;
        self
    }
    /// 在生成的适配代码中启用窗口私有缩放设置。
    pub fn with_dpi_settings(mut self) -> Self {
        self.dpi_settings = true;
        self
    }
    /// 允许窗口显示最小化按钮。
    pub fn minimize(mut self) -> Self {
        self.minimize = true;
        self
    }
    /// 将固定布局渲染成对话框资源文本。
    pub fn render(self, body: Layout) -> Result<String, Error> {
        let (height, items) = body.layout(self.width)?;
        self.resource(height, &items, "")
    }

    /// 向标准输出依次写出对话框资源和可缩放布局代码。
    pub fn emit_resizable(self, body: Layout) -> Result<(), Error> {
        let (rc, rust) = self.resizable(body)?;
        print!("{rc}// --- dialog-layout:resize.rs ---\n{rust}");
        Ok(())
    }

    /// 编译应用的主对话框资源及缩放适配代码。
    pub fn compile_app(self, body: Layout) -> Result<(), Error> {
        let (rc, adapter) = self.resizable(body)?;
        compile_resources(&rc, &adapter, None);
        Ok(())
    }

    /// 同时编译主窗口、附加对话框及图标等资源。
    pub fn compile_window(self, body: Layout, window: WindowResources<'_>) -> Result<(), Error> {
        let (rc, adapter) = self.resizable(body)?;
        compile_resources(&rc, &adapter, Some(window));
        Ok(())
    }

    /// 从基础和扩展布局推导控件伸展规则，生成资源及 Rust 适配代码。
    pub fn resizable(self, mut body: Layout) -> Result<(String, String), Error> {
        let mut next = u16::MAX;
        body.controls(&mut |c| {
            if c.id == 0 && c.anonymous() {
                next = next.saturating_sub(1);
                c.id = next;
            }
        });
        if next == 0 {
            return Err(Error::InvalidId);
        }
        let (height, base) = body.clone().layout(self.width)?;
        let rc = self.resource(height, &base, " | WS_THICKFRAME | WS_MAXIMIZEBOX")?;
        // Sample extra space, not a second DPI: unchanged edges stay anchored.
        let (_, expanded) = body.height(height + 1200).layout(self.width + 1200)?;
        let mut rust = format!(
            "const BASE: [i32; 2] = [{}, {height}];\nconst ITEMS: &[(i32, [i32; 4], [i32; 4])] = &[\n",
            self.width
        );
        for ((item, a), (_, b)) in base.into_iter().zip(expanded) {
            let size = [a.x, a.y, a.width, item.height(a)];
            let grow = [b.x - a.x, b.y - a.y, b.width - a.width, b.height - a.height];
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

    /// 将已定位的控件和窗口属性编码为完整资源定义。
    fn resource(
        self,
        height: u16,
        items: &[(Control, Rect)],
        style: &str,
    ) -> Result<String, Error> {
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
            writeln!(output, "    {}", item.render(*rect)?).unwrap();
        }
        output.push_str("END\n");
        Ok(output)
    }
}

/// 转义资源字符串，拒绝无法安全表示的控制字符。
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
    /// 只有非交互标签和分组框允许省略资源编号。
    fn anonymous(&self) -> bool {
        use Widget::*;
        matches!(self.kind, Label | Paragraph | Right | Group)
    }

    // Windows needs the expanded height both in the resource and on resize.
    /// 计算原生资源高度，为下拉列表预留展开空间。
    fn height(&self, r: Rect) -> u16 {
        match self.kind {
            Widget::ComboBox | Widget::EditableCombo => r.height.max(120),
            _ => r.height,
        }
    }

    /// 把单个控件的样式、标识和坐标转换成资源语句。
    fn render(&self, r: Rect) -> Result<String, Error> {
        use Widget::*;
        let id = match self.id {
            0 if self.anonymous() => -1,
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
        let h = self.height(r);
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
            EditableCombo => (
                "COMBOBOX",
                "CBS_DROPDOWN | CBS_AUTOHSCROLL | WS_VSCROLL | WS_TABSTOP",
            ),
            Report => (
                "SysListView32",
                "LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER | WS_TABSTOP | WS_BORDER",
            ),
            Bitmap => ("Static", "SS_BITMAP | SS_CENTERIMAGE | WS_BORDER"),
            ComboBox => ("COMBOBOX", "CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP"),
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
        let flags = match (self.hidden, style) {
            (false, _) => style.to_owned(),
            (true, "") => "NOT WS_VISIBLE".into(),
            (true, _) => format!("{style} | NOT WS_VISIBLE"),
        };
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

/// 在 Cargo 构建目录写出适配源码并调用资源编译器。
fn compile_resources(layout: &str, adapter: &str, window: Option<WindowResources<'_>>) {
    use std::{env, fs, path::PathBuf, process::Command};
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("run from a Cargo build script"));
    fs::write(
        out.join("window_thread.rs"),
        include_str!("../native/window_thread.rs"),
    )
    .unwrap();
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
