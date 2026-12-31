use super::*;

/// 验证只有声明了设置动作的应用才会将它排在首位。
#[test]
fn settings_is_first_only_when_available() {
    let input = r#"[{"id":"other.tool","name":"A","status":"ready","groups":[],"version":"1",
       "actions":{"a":"A","b":"B","c":"C","d":"D","e":"E","f":"F","g":"G","settings":"S"}}]"#;
    let apps = App::parse(input).unwrap();
    let keys: Vec<_> = actions(&apps[0]).map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["settings", "a", "b", "c", "d", "e", "f", "g"]);
    assert_eq!(actions(&apps[0]).nth(6).unwrap().1, "F");
    let inactive = App::parse(&input.replace("ready", "duplicate")).unwrap();
    assert!(settings(&inactive[0]).is_none() && actions(&inactive[0]).next().is_none());
    let failed = App::parse(&input.replace("ready", "cleanup_failed")).unwrap();
    assert!(status(&failed[0]).contains("隔离") && actions(&failed[0]).next().is_none());
}
