//! App-side v1 adapter. Every DLL owns its own slot and implements its own operations.
pub use plughelm_sdk::{Input, Session};
use std::sync::Mutex;

#[cfg(feature = "catalog")]
pub mod catalog;

/// 每个 App 自己决定如何创建业务对象、响应请求及回收资源。
pub trait Resident: Sized {
    /// 仅在绑定后调用，失败时丢弃本次绑定。
    fn start(host: Session, data: &str) -> Option<Self>;
    /// 仅接收运行期间的动作和查询，拒绝未知操作。
    fn handle(&mut self, input: Input<'_>) -> bool;
    /// 消费本实例并回收所有线程；返回失败时由 Runtime 隔离模块。
    fn stop(self) -> bool;
}

pub enum Instance<T> {
    Idle,
    Bound(Session),
    Running(T),
}

/// 校验调用顺序并只操作入口传入的实例槽。并发或重入请求直接失败。
///
/// # Safety
/// 调用方须满足 Input::decode 的缓冲区约束，绑定的会话须有效至停止完成。
pub unsafe fn call<T: Resident>(
    slot: &Mutex<Instance<T>>,
    op: u32,
    data: *const u8,
    len: usize,
) -> i32 {
    use Instance::*;
    plughelm_sdk::status(|| {
        let input = unsafe { Input::decode(op, data, len) }?;
        let mut app = slot.try_lock().ok()?;
        match (input, &mut *app) {
            (Input::Bind(host), Idle) => *app = Bound(host),
            (Input::Start(path), Bound(host)) => {
                *app = T::start(*host, path).map_or(Idle, Running);
                return Some(matches!(*app, Running(_)));
            }
            (Input::Stop, Running(_)) => {
                let Running(state) = std::mem::replace(&mut *app, Idle) else {
                    unreachable!()
                };
                return Some(state.stop());
            }
            (msg @ (Input::Action(_) | Input::Query(..)), Running(state)) => {
                return Some(state.handle(msg));
            }
            _ => return None,
        }
        Some(true)
    })
}

/// 在调用方 DLL 导出唯一的 v1 入口；实例槽由该 DLL 显式提供。
#[macro_export]
macro_rules! export {
    ($slot:ident) => {
        /// 将原始调用交给本模块的实例。
        ///
        /// # Safety
        /// 缓冲区与会话必须满足 plughelm_app::call 的约束。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn plughelm_v1(op: u32, data: *const u8, len: usize) -> i32 {
            unsafe { $crate::call(&$slot, op, data, len) }
        }
    };
}

/// 读取当前会话的默认缩放；0 表示跟随系统，缺失或格式错误交由调用方提示或回退。
#[cfg(feature = "dpi")]
pub fn default_dpi(host: Session) -> Result<i32, &'static str> {
    host.request(plughelm_sdk::QUERY, "@ui.dpi.v1")?
        .parse()
        .ok()
        .filter(|n| matches!(n, 0 | 48..=960))
        .ok_or("无效的默认 DPI")
}
