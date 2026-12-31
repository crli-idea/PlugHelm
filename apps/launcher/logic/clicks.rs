//! Windows reports a double at the second press and may still send a final release.
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Clicks {
    pressed: Option<Instant>,
    pending: Option<usize>,
    suppress: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Ignore,
    Single,
    Wait(u32),
}

impl Clicks {
    /// 记录本次按下时间并清除上一手势的抑制状态。
    pub fn press(&mut self, now: Instant) {
        self.pressed = Some(now);
        self.suppress = None;
    }

    /// 根据按下时间和双击设置决定立即执行、延迟单击或忽略本次释放。
    pub fn release(
        &mut self,
        now: Instant,
        at: usize,
        keys: &[String; 3],
        delay: u32,
        system: u32,
    ) -> Decision {
        let held = self.pressed.take().map_or(0, |t| {
            now.duration_since(t).as_millis().min(system.into()) as u32
        });
        if self.suppress.take().is_some_and(|until| now < until) {
            return Decision::Ignore;
        }
        let remaining = if delay == 0 {
            system
        } else {
            delay.min(system)
        }
        .saturating_sub(held);
        if keys[1] == "same" || keys[1] == keys[0] || remaining == 0 {
            return Decision::Single;
        }
        self.pending = Some(at);
        Decision::Wait(remaining)
    }

    /// 等待到期后取走待执行的单击，防止重复派发。
    pub fn expire(&mut self) -> Option<usize> {
        self.pending.take()
    }

    /// 中断单击等待并处理双击带来的后续释放，保证一次手势只触发一个动作。
    pub fn interrupt(&mut self, now: Instant, double: bool, system: u32) -> Option<usize> {
        self.pressed = None;
        let pending = self.pending.take();
        if !double {
            return Some(2);
        }
        self.suppress = Some(now + Duration::from_millis(system.into()));
        // Never dispatch a second, different action after a single already fired.
        pending.map(|_| 1)
    }
}

#[cfg(test)]
#[path = "../test/clicks.rs"]
mod tests;
