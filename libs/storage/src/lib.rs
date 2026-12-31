mod replace;
pub use replace::replace;

/// 供独立生成的原生适配器嵌入同一实现，不要求使用方额外链接此库。
pub const SOURCE: &str = include_str!("replace.rs");
