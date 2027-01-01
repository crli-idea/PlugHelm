//! Optional v1 client. No global binding, App identity, OS or Core dependency.
/// 解析启动载荷。两条绝对路径分别属于本实例的数据树和程序树。
pub fn paths(payload: &str) -> Option<(&std::path::Path, &std::path::Path)> {
    let (data, program) = payload.split_once('\0')?;
    let paths = (std::path::Path::new(data), std::path::Path::new(program));
    (paths.0.is_absolute() && paths.1.is_absolute() && !program.contains('\0')).then_some(paths)
}

pub const LIST: u8 = 1;
pub const PROBE: u8 = 2;
pub const EXIT: u8 = 4;
pub const ACTION: u8 = 5;
pub const QUERY: u8 = 9;
pub const STOP_INSTANCE: u8 = 12;
pub const START_INSTANCE: u8 = 13;
pub const SESSION_INFO: u8 = 14;

pub type Request = unsafe extern "C" fn(u64, u32, *const u8, usize, *mut u8, usize) -> isize;

/// Borrowed from the host. All callers must finish before the instance stops.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Session {
    token: u64,
    request: Option<Request>,
}

impl Session {
    /// 用宿主提供的标记和请求回调构造借用会话。
    ///
    /// # Safety
    /// Both fields must belong to the same live v1 binding, valid until the last call.
    pub unsafe fn from_parts(token: u64, request: Request) -> Self {
        Self {
            token,
            request: Some(request),
        }
    }

    /// 向宿主发送操作，按操作类型分配回复缓冲区并验证返回长度。
    pub fn request(self, op: u8, body: &str) -> Result<String, &'static str> {
        let mut out = match op {
            ACTION | EXIT | STOP_INSTANCE | START_INSTANCE => Vec::new(),
            _ => vec![0; 65536],
        };
        let n = unsafe {
            (self.request.ok_or("无效会话")?)(
                self.token,
                op.into(),
                body.as_ptr(),
                body.len(),
                out.as_mut_ptr(),
                out.len(),
            )
        };
        if n < 0 || n as usize > out.len() {
            return Err(match n {
                -2 => "有多个应用提供该能力",
                -3 => "目标正忙，请稍后再试",
                -4 => "目标不可用或已停止",
                -5 => "应用执行失败",
                -6 => "无法读取应用目录或校验文件",
                -7 => "返回的内容过大",
                -8 => "目标清理失败，已隔离，请重启会话",
                _ => "请求失败",
            });
        }
        out.truncate(n as usize);
        String::from_utf8(out).map_err(|_| "响应格式错误")
    }
}

/// Decoded arguments only. The caller decides which operations are valid in its current state.
pub enum Input<'a> {
    Bind(Session),
    Start(&'a str),
    Action(&'a str),
    Stop,
    Query(&'a str, Reply<'a>),
}

#[repr(C)]
struct Query {
    name: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
}

pub struct Reply<'a> {
    output: &'a mut [std::mem::MaybeUninit<u8>],
    written: &'a mut usize,
}

impl Reply<'_> {
    /// 将完整查询结果写入调用方缓冲区，容量不足时拒绝截断。
    pub fn write(self, value: &str) -> bool {
        if value.len() > self.output.len() {
            return false;
        }
        for (slot, byte) in self.output.iter_mut().zip(value.bytes()) {
            slot.write(byte);
        }
        *self.written = value.len();
        true
    }
}

/// 检查指针、长度和 UTF-8 编码后借用请求文字。
unsafe fn text<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if ptr.is_null() || !(1..=65536).contains(&len) {
        return None;
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).ok()
}

impl<'a> Input<'a> {
    /// 将本次 ABI 调用解码为类型化参数，操作是否可执行由实例决定。
    ///
    /// # Safety
    /// Pass live v1 arguments with disjoint query buffers for this call only.
    /// The returned borrows expire on return; a bound Session expires on STOP.
    pub unsafe fn decode(op: u32, data: *const u8, len: usize) -> Option<Self> {
        if len != 0 && data.is_null() {
            return None;
        }
        match op {
            1 => unsafe { text(data, len) }.map(Self::Start),
            2 => unsafe { text(data, len) }.map(Self::Action),
            3 if len == 0 => Some(Self::Stop),
            4 if len == size_of::<Session>() => {
                let session = unsafe { data.cast::<Session>().read_unaligned() };
                session.request?;
                Some(Self::Bind(session))
            }
            5 if len == size_of::<Query>() => {
                let q = unsafe { data.cast::<Query>().read_unaligned() };
                if q.out.is_null() || q.capacity > 65536 {
                    return None;
                }
                let name = unsafe { text(q.name, q.len) }?;
                let written = unsafe { q.written.as_mut()? };
                let output = unsafe { std::slice::from_raw_parts_mut(q.out.cast(), q.capacity) };
                Some(Self::Query(name, Reply { output, written }))
            }
            _ => None,
        }
    }
}

/// 将失败或可捕获的 panic 转为 ABI 错误码，避免跨入口展开。
pub fn status(call: impl FnOnce() -> Option<bool> + std::panic::UnwindSafe) -> i32 {
    i32::from(!matches!(std::panic::catch_unwind(call), Ok(Some(true))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 模拟按会话标记返回数据的宿主，构造长度越界响应。
    unsafe extern "C" fn host(
        token: u64,
        op: u32,
        _: *const u8,
        _: usize,
        out: *mut u8,
        cap: usize,
    ) -> isize {
        match op as u8 {
            LIST if cap > 0 => {
                unsafe { out.write(token as u8) };
                1
            }
            PROBE => cap as isize + 1,
            ACTION if cap == 0 => 0,
            STOP_INSTANCE => -8,
            _ => -3,
        }
    }

    /// 验证无效结果和 panic 都转换为入口错误码。
    #[test]
    fn abi_errors_and_panics_remain_inside_the_entry() {
        assert_eq!(status(|| Some(true)), 0);
        assert_ne!(status(|| None), 0);
        assert_ne!(status(|| Some(false)), 0);
        assert_ne!(status(|| panic!("invalid operation")), 0);
    }

    /// 验证会话互不串用并拒绝越界回复。
    #[test]
    fn isolated_sessions_and_reply_bounds() {
        let a = unsafe { Session::from_parts(65, host) };
        let b = unsafe { Session::from_parts(66, host) };
        assert_eq!(b.request(LIST, ""), Ok("B".into()));
        assert_eq!(a.request(LIST, ""), Ok("A".into()));
        assert!(a.request(PROBE, "").is_err());
        assert!(b.request(ACTION, "example.test/open").is_ok());
        assert!(b.request(START_INSTANCE, "example.test").is_err());
        assert!(
            a.request(STOP_INSTANCE, "example.test")
                .unwrap_err()
                .contains("清理失败")
        );
    }

    /// 验证无效指针和长度被拒绝，查询结果不会被截断。
    #[test]
    fn rejects_malformed_inputs_and_never_truncates_query() {
        unsafe {
            for (op, len) in [(1, 0), (2, 0), (4, 1), (5, 8), (3, 1), (9, 0), (1, 65537)] {
                assert!(Input::decode(op, std::ptr::null(), len).is_none());
            }
            let empty = [0u8; size_of::<Session>()];
            assert!(Input::decode(4, empty.as_ptr(), empty.len()).is_none());
            assert!(Input::decode(2, [255].as_ptr(), 1).is_none());
            assert!(matches!(
                Input::decode(3, std::ptr::null(), 0),
                Some(Input::Stop)
            ));
            let mut out = [0; 3];
            let mut written = 99;
            let query = Query {
                name: b"key".as_ptr(),
                len: 3,
                out: out.as_mut_ptr(),
                capacity: 3,
                written: &mut written,
            };
            for value in ["long", "yes"] {
                let Some(Input::Query("key", reply)) =
                    Input::decode(5, (&raw const query).cast(), size_of::<Query>())
                else {
                    panic!()
                };
                if !reply.write(value) {
                    assert_eq!(out, [0; 3]);
                    assert_eq!(written, 99);
                }
            }
            assert_eq!(written, 3);
            assert_eq!(&out, b"yes");
        }
    }
}
