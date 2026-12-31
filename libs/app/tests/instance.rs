use plughelm_app::{Input, Instance, Resident, Session, call};
use std::sync::Mutex;

/// 用会话标记区分两个独立调用方，并模拟有效和无效的默认 DPI。
unsafe extern "C" fn host(
    token: u64,
    op: u32,
    _: *const u8,
    _: usize,
    out: *mut u8,
    cap: usize,
) -> isize {
    let value = match op as u8 {
        plughelm_sdk::QUERY | plughelm_sdk::PROBE => token.to_string(),
        _ => return -4,
    };
    if value.len() > cap {
        return -7;
    }
    unsafe { out.copy_from_nonoverlapping(value.as_ptr(), value.len()) };
    value.len() as isize
}
struct Sample(Session);
impl Resident for Sample {
    /// 以无效路径模拟启动失败。
    fn start(host: Session, path: &str) -> Option<Self> {
        (path == "data").then_some(Self(host))
    }
    /// 仅当动作中的标记和实例绑定的会话一致才成功。
    fn handle(&mut self, input: Input<'_>) -> bool {
        matches!(input,Input::Action(id) if self.0.request(plughelm_sdk::PROBE, "").as_deref()==Ok(id))
    }
    /// 第二个实例模拟清理失败。
    fn stop(self) -> bool {
        self.0.request(plughelm_sdk::PROBE, "").as_deref() != Ok("961")
    }
}

/// 交错绑定、调用及停机，验证失败、重入和重新绑定不影响另一个实例。
#[test]
fn independent_bindings() {
    let a = Mutex::new(Instance::<Sample>::Idle);
    let b = Mutex::new(Instance::<Sample>::Idle);
    let bind = |slot, token| unsafe {
        let session = Session::from_parts(token, host);
        call(slot, 4, (&raw const session).cast(), size_of::<Session>()) == 0
    };
    let send = |slot, op, body: &str| unsafe { call(slot, op, body.as_ptr(), body.len()) == 0 };
    assert!(!send(&a, 1, "data"));
    assert!(bind(&a, 96) && bind(&b, 961));
    assert!(!bind(&a, 144) && !send(&a, 1, "fail"));
    assert!(!send(&a, 1, "data") && bind(&a, 144));
    assert!(send(&a, 1, "data") && send(&b, 1, "data"));
    assert!(!send(&a, 2, "961") && send(&b, 2, "961"));
    let guard = a.lock().unwrap();
    assert!(!send(&a, 2, "144"));
    drop(guard);
    assert!(!send(&b, 3, "") && send(&a, 2, "144"));
    assert!(send(&a, 3, "") && !send(&a, 2, "144"));
    assert!(bind(&a, 0) && send(&a, 1, "data") && send(&a, 3, ""));
}

/// 默认 DPI 支持系统值及有效端点，不能把无效值当成系统值。
#[test]
#[cfg(feature = "dpi")]
fn dpi_range() {
    for n in [0, 47, 48, 960, 961] {
        let session = unsafe { Session::from_parts(n, host) };
        assert_eq!(
            plughelm_app::default_dpi(session).ok(),
            match n {
                0 | 48 | 960 => Some(n as i32),
                _ => None,
            }
        );
    }
}

/// 非就绪项不能提供动作或能力，嵌套目录不得用展示名或标识代替。
#[test]
#[cfg(feature = "catalog")]
fn inactive_entries_are_not_targets() {
    use plughelm_app::catalog::App;
    let data = r#"[{"id":"test.one","name":"","version":"1","status":"ready","groups":[["dir","name"]],"folder":"custom","actions":{"open":"Open"},"provides":{"a.b":"open"}}]"#;
    let app = App::parse(data).unwrap().pop().unwrap();
    assert_eq!(app.route("open"), "test.one/open");
    assert_eq!(app.name, "test.one");
    assert_eq!(app.groups[0].0, "dir");
    assert_eq!(app.folder, "custom");
    assert_eq!(app.provides["a.b"], "open");
    let inactive = App::parse(&data.replace("ready", "duplicate"))
        .unwrap()
        .pop()
        .unwrap();
    assert!(inactive.actions.is_empty() && inactive.provides.is_empty());
    assert!(App::parse("[{}]").is_err());
}
