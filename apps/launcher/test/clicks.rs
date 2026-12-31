use super::*;
use Decision::*;

/// 验证单击、双击和中断手势都不会重复触发动作。
#[test]
fn only_one_action_per_gesture() {
    let mut c = Clicks::default();
    let t = Instant::now();
    let keys = ["open", "menu", "none"].map(String::from);
    c.press(t);
    assert_eq!(
        c.release(t + Duration::from_millis(30), 42, &keys, 100, 500),
        Wait(70)
    );
    assert_eq!(
        c.interrupt(t + Duration::from_millis(80), true, 500),
        Some(1)
    );
    assert_eq!(c.expire(), None);
    assert_eq!(
        c.release(t + Duration::from_millis(95), 42, &keys, 100, 500),
        Ignore
    );
    c.press(t);
    assert_eq!(c.release(t, 13, &keys, 100, 500), Wait(100));
    assert_eq!(c.expire(), Some(13));
    assert_eq!(c.interrupt(t + Duration::from_millis(150), true, 500), None);
    c.press(t);
    assert_eq!(c.release(t, 15, &keys, 0, 500), Wait(500));
    assert_eq!(c.interrupt(t, false, 500), Some(2));
    assert_eq!(c.expire(), None);
    assert_eq!(
        c.release(t, 15, &crate::config::DEFAULTS.map(String::from), 100, 500),
        Single
    );
}
