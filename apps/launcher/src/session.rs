//! Management is a versioned capability, not a filename or a provider ID.
type Reply<T> = Result<T, &'static str>;
pub type Menu = (String, Vec<(String, String)>);
const VIEW: &str = "management.open.v1";
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Session {
    token: u64,
    request: unsafe extern "C" fn(u64, u32, *const u8, usize, *mut u8, usize) -> isize,
}
impl Session {
    fn call(&self, op: u32, body: &str, output: &mut [u8]) -> Reply<usize> {
        let n = unsafe {
            (self.request)(
                self.token,
                op,
                body.as_ptr(),
                body.len(),
                output.as_mut_ptr(),
                output.len(),
            )
        };
        if n < 0 || n as usize > output.len() {
            return Err(match n {
                -2 => "有多个应用提供该能力。",
                -3 => "目标正忙，请稍后再试。",
                -4 => "目标不可用或已停止。",
                -5 => "应用执行失败。",
                -6 => "无法读取应用目录或校验文件。",
                -7 => "返回的内容过大。",
                _ => "请求失败。",
            });
        }
        Ok(n as usize)
    }
    pub fn invoke(&self, action: &str) -> Reply<()> {
        self.call(5, action, &mut []).map(|_| ())
    }
    pub fn open(&self) -> Reply<()> {
        self.invoke(&format!("@{VIEW}"))
    }
    pub fn exit(&self) -> bool {
        self.call(4, "", &mut []).is_ok()
    }
    pub fn menus(&self) -> Reply<(bool, Vec<Menu>)> {
        let mut buf = vec![0; 65536];
        let n = self.call(1, "", &mut buf)?;
        let items = serde_json::from_slice::<Vec<serde_json::Value>>(&buf[..n])
            .map_err(|_| "应用目录格式错误。")?;
        let available = items
            .iter()
            .filter(|app| app["provides"][VIEW].is_string())
            .count()
            == 1;
        let rows = items
            .into_iter()
            .filter_map(|app| {
                let id = app["id"].as_str()?;
                let actions = app["actions"]
                    .as_object()?
                    .iter()
                    .filter_map(|(key, name)| {
                        Some((format!("{id}/{key}"), name.as_str()?.to_owned()))
                    })
                    .collect::<Vec<_>>();
                (!actions.is_empty()).then_some((app["name"].as_str()?.to_owned(), actions))
            })
            .collect();
        Ok((available, rows))
    }
}

#[repr(C)]
pub struct Query {
    name: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
}

impl Query {
    pub unsafe fn respond(self, dpi: i32) -> bool {
        const NAME: &[u8] = b"ui.dpi.v1";
        if self.name.is_null()
            || self.len != NAME.len()
            || self.written.is_null()
            || self.out.is_null()
            || unsafe { std::slice::from_raw_parts(self.name, self.len) } != NAME
        {
            return false;
        }
        let text = dpi.to_string();
        if text.len() > self.capacity {
            return false;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), self.out, text.len());
            self.written.write(text.len());
        }
        true
    }
}
