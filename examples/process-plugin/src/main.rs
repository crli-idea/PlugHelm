use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

fn main() -> io::Result<()> {
    eprintln!("event=startup phase=begin");
    let stdin = io::stdin();
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in stdin.lock().lines() {
        let line = line?;
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => {
                writeln!(output, "{{\"id\":0,\"ok\":false,\"error\":\"invalid_request\"}}")?;
                continue;
            }
        };
        let id = request.get("id").and_then(Value::as_u64).unwrap_or(0);
        let operation = request.get("op").and_then(Value::as_str).unwrap_or_default();
        let result = match operation {
            "start" => Ok(String::new()),
            "call" if request["payload"]["action"] == "ping" => Ok("pong".into()),
            "call" => Err("invalid_action"),
            "stop" => Ok(String::new()),
            _ => Err("unknown_operation"),
        };
        let response = match result {
            Ok(value) => json!({"id": id, "ok": true, "result": value}),
            Err(error) => json!({"id": id, "ok": false, "error": error}),
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
        if operation == "stop" {
            break;
        }
    }
    eprintln!("event=shutdown phase=complete");
    Ok(())
}
