pub mod catalog;
use std::io::{self, ErrorKind::InvalidData, Read, Write};

pub const LIST: u8 = 1;
pub const PROBE: u8 = 2;
pub const HELLO: u8 = 3;
pub const EXIT: u8 = 4;
pub const ACTION: u8 = 5;
pub const START: u8 = 6;
pub const WAIT: u8 = 8;
const OK: u8 = 128;
const ERROR: u8 = 255;
const LIMIT: usize = 65536;

pub type Reply = Result<String, &'static str>;

// A clean EOF is valid only before the first byte of the next frame.
fn header(input: &mut impl Read, id: u32, max: usize) -> io::Result<Option<(u8, usize)>> {
    let mut buf = [0; 12];
    if input.read(&mut buf[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut buf[1..])?;
    let len = u32::from_be_bytes(buf[8..].try_into().unwrap()) as usize;
    if &buf[..3] != b"PH\x01" || buf[4..8] != id.to_be_bytes() || len > max {
        return Err(io::Error::new(InvalidData, "invalid frame header"));
    }
    Ok(Some((buf[3], len)))
}

fn send(out: &mut impl Write, id: u32, op: u8, body: &[u8]) -> io::Result<()> {
    if body.len() > LIMIT {
        return Err(io::Error::new(InvalidData, "response too large"));
    }
    out.write_all(&[b'P', b'H', 1, op])?;
    out.write_all(&id.to_be_bytes())?;
    out.write_all(&(body.len() as u32).to_be_bytes())?;
    out.write_all(body)?;
    out.flush()
}

pub fn serve(mut handle: impl FnMut(u8, &str) -> Reply) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    for id in 1..=u32::MAX {
        let Some((op, size)) = header(&mut input, id, LIMIT)? else {
            break;
        };
        if size != 0 && !matches!(op, ACTION | START) {
            return Err(InvalidData.into());
        }
        let mut payload = vec![0; size];
        input.read_exact(&mut payload)?;
        let body = std::str::from_utf8(&payload).map_err(|_| InvalidData)?;
        match handle(op, body) {
            Ok(body) => {
                send(&mut out, id, OK, body.as_bytes())?;
                if op == EXIT {
                    break;
                }
            }
            Err(code) => send(&mut out, id, ERROR, code.as_bytes())?,
        }
    }
    Ok(())
}

pub fn request(
    input: &mut impl Read,
    out: &mut impl Write,
    id: u32,
    op: u8,
    data: &str,
) -> io::Result<Reply> {
    send(out, id, op, data.as_bytes())?;
    let (status, size) = header(input, id, LIMIT)?.ok_or(InvalidData)?;
    let mut body = vec![0; size];
    input.read_exact(&mut body)?;
    match status {
        OK => Ok(Ok(String::from_utf8(body).map_err(|_| InvalidData)?)),
        ERROR => {
            // The peer owns the bytes; only expose known v1 codes as static strings.
            const CODES: &[&str] = &[
                "already_running",
                "session_lock",
                "invalid_location",
                "load_failed",
                "invalid_abi",
                "context_failed",
                "not_authorized",
                "app_failed",
                "cleanup_failed",
                "catalog_io",
                "invalid_policy",
                "busy",
                "missing",
                "unavailable",
                "invalid_action",
                "not_ready",
                "unsupported",
            ];
            Ok(Err(CODES
                .iter()
                .copied()
                .find(|s| s.as_bytes() == body)
                .unwrap_or("runtime_error")))
        }
        _ => Err(InvalidData.into()),
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub id: String,
    pub current: String,
    pub operation: String,
    #[serde(default)]
    pub files: std::collections::BTreeMap<String, String>,
}
#[derive(serde::Deserialize, serde::Serialize)]
pub struct Revision {
    pub caller: String,
    pub change: Change,
}
