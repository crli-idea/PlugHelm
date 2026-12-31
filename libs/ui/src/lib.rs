//! Layout in logical units. Only the optional resource backend knows Win32.
#[cfg(feature = "win32-rc")]
pub mod dpi;
#[cfg(feature = "win32-rc")]
pub mod win32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    ZeroColumns,
    TooSmall,
    Overflow,
    InvalidText,
    InvalidId,
    DuplicateId(u16),
}
impl std::fmt::Display for Error {
    /// 给布局错误附上统一的诊断前缀。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "dialog layout: {self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Clone)]
enum Kind<T> {
    Item(T),
    Space,
    Stack(usize),
    Grid(u16),
    Overlay,
    Frame(Option<T>, [u16; 4]),
}
#[derive(Clone)]
pub struct Node<T> {
    kind: Kind<T>,
    children: Vec<Node<T>>,
    min: [u16; 2],
    gap: u16,
    grow: bool,
}
impl<T> Node<T> {
    /// 以节点类型、间距和子项初始化布局节点。
    fn new(kind: Kind<T>, gap: u16, items: impl IntoIterator<Item = Self>) -> Self {
        Self {
            kind,
            children: items.into_iter().collect(),
            min: [0, 0],
            gap,
            grow: false,
        }
    }
    /// 创建带最小宽高的叶子控件。
    pub fn item(value: T, width: u16, height: u16) -> Self {
        Self::new(Kind::Item(value), 0, [])
            .width(width)
            .height(height)
    }
    /// 指定节点的最小宽度。
    pub fn width(mut self, n: u16) -> Self {
        self.min[0] = n;
        self
    }
    /// 指定节点的最小高度。
    pub fn height(mut self, n: u16) -> Self {
        self.min[1] = n;
        self
    }
    /// 允许节点分配容器中的剩余空间。
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }
    /// 为内容添加四边内缩和可选的外框控件。
    pub fn frame(self, value: Option<T>, insets: [u16; 4]) -> Self {
        Self::new(Kind::Frame(value, insets), 0, [self])
    }
    /// 为四边添加相同的留白。
    pub fn padding(self, n: u16) -> Self {
        self.frame(None, [n; 4])
    }

    /// 自底向上测量各节点的最小尺寸，拒绝无法容纳的布局。
    fn measure(&mut self) -> Result<(), Error> {
        let n = self.children.len();
        if n == 0 && !matches!(self.kind, Kind::Item(_) | Kind::Space) {
            return Err(Error::Empty);
        }
        if n > u16::MAX as usize {
            return Err(Error::Overflow);
        }
        for child in &mut self.children {
            child.measure()?;
        }
        for axis in 0..2 {
            let lengths = self.children.iter().map(|c| u64::from(c.min[axis]));
            let max = lengths.clone().max().unwrap_or_default();
            let gap = u64::from(self.gap);
            let needed = match self.kind {
                Kind::Stack(d) if d == axis => lengths.sum::<u64>() + gap * (n - 1) as u64,
                Kind::Frame(_, pad) => max + u64::from(pad[axis]) + u64::from(pad[axis + 2]),
                Kind::Grid(0) => return Err(Error::ZeroColumns),
                Kind::Grid(cols) => {
                    let count = if axis == 0 {
                        cols
                    } else {
                        (n as u16).div_ceil(cols)
                    };
                    (max + gap) * u64::from(count) - gap
                }
                _ => max,
            };
            self.min[axis] = self.min[axis].max(needed.try_into().map_err(|_| Error::Overflow)?);
        }
        Ok(())
    }

    /// 在给定宽度下计算总高度和每个控件的矩形。
    pub fn layout(mut self, width: u16) -> Result<(u16, Vec<(T, Rect)>), Error> {
        self.measure()?;
        let height = self.min[1];
        if width < self.min[0] || width == 0 || height == 0 {
            return Err(Error::TooSmall);
        }
        let mut result = vec![];
        self.place([0, 0], [width, height], &mut result)?;
        Ok((height, result))
    }

    /// 按容器规则递归分配位置，将控件及其矩形写入结果。
    fn place(self, pos: [u16; 2], size: [u16; 2], out: &mut Vec<(T, Rect)>) -> Result<(), Error> {
        let rect = Rect {
            x: pos[0],
            y: pos[1],
            width: size[0],
            height: size[1],
        };
        let gap = self.gap;
        let children = self.children;
        match self.kind {
            Kind::Item(value) => {
                if size.contains(&0) {
                    return Err(Error::TooSmall);
                }
                out.push((value, rect));
            }
            Kind::Space => {}
            Kind::Frame(value, [l, t, r, b]) => {
                for child in children {
                    child.place(
                        [pos[0] + l, pos[1] + t],
                        [size[0] - l - r, size[1] - t - b],
                        out,
                    )?;
                }
                if let Some(v) = value {
                    out.push((v, rect));
                }
            }
            Kind::Overlay => {
                for child in children {
                    child.place(pos, size, out)?;
                }
            }
            Kind::Stack(d) => stack(children, d, gap, pos, size, out)?,
            Kind::Grid(cols) => {
                let cols = usize::from(cols);
                let rows = children.len().div_ceil(cols);
                for (i, child) in children.into_iter().enumerate() {
                    let (x, w) = cell(i % cols, cols, size[0], gap);
                    let (y, h) = cell(i / cols, rows, size[1], gap);
                    child.place([pos[0] + x, pos[1] + y], [w, h], out)?;
                }
            }
        }
        Ok(())
    }
}

/// 用相邻边界之差均分网格空间，避免取整误差累积。
fn cell(index: usize, count: usize, total: u16, gap: u16) -> (u16, u16) {
    let free = usize::from(total) - (count - 1) * usize::from(gap);
    let left = index * free / count;
    (
        (left + index * usize::from(gap)) as u16,
        ((index + 1) * free / count - left) as u16,
    )
}

/// 沿指定轴排列子项，将富余空间分给可伸展的节点。
fn stack<T>(
    items: Vec<Node<T>>,
    d: usize,
    gap: u16,
    pos: [u16; 2],
    size: [u16; 2],
    out: &mut Vec<(T, Rect)>,
) -> Result<(), Error> {
    let mut extra = usize::from(size[d]) - (items.len() - 1) * usize::from(gap);
    let mut growing = 0;
    for item in &items {
        extra -= usize::from(item.min[d]);
        growing += usize::from(item.grow);
    }
    let mut offset = 0usize;
    for item in items {
        let mut at = pos;
        let mut extent = size;
        at[d] += offset as u16;
        extent[d] = item.min[d];
        if item.grow {
            let share = extra / growing;
            extent[d] += share as u16;
            extra -= share;
            growing -= 1;
        }
        offset += usize::from(extent[d]) + usize::from(gap);
        item.place(at, extent, out)?;
    }
    Ok(())
}

/// 将子项按指定间距横向排列。
pub fn row<T>(gap: u16, items: impl IntoIterator<Item = Node<T>>) -> Node<T> {
    Node::new(Kind::Stack(0), gap, items)
}
/// 将子项按指定间距纵向排列。
pub fn column<T>(gap: u16, items: impl IntoIterator<Item = Node<T>>) -> Node<T> {
    Node::new(Kind::Stack(1), gap, items)
}
/// 按列数和间距将子项排入等分网格。
pub fn grid<T>(columns: u16, gap: u16, items: impl IntoIterator<Item = Node<T>>) -> Node<T> {
    Node::new(Kind::Grid(columns), gap, items)
}
/// 创建吸收剩余空间的空白节点。
pub fn spacer<T>() -> Node<T> {
    Node::new(Kind::Space, 0, []).grow()
}
/// 让互斥页面共用同一区域，由调用方控制可见性。
pub fn overlay<T>(items: impl IntoIterator<Item = Node<T>>) -> Node<T> {
    Node::new(Kind::Overlay, 0, items)
}
/// 为左栏指定宽度，让右栏填充剩余区域。
pub fn split<T>(width: u16, gap: u16, left: Node<T>, right: Node<T>) -> Node<T> {
    row(gap, [left.width(width), right.grow()])
}
