use super::App;

#[test]
fn settings_is_first_only_when_available() {
    let input = r#"[{"id":"other.tool","name":"A","status":"ready","groups":[],"version":"1",
       "actions":{"a":"A","b":"B","c":"C","d":"D","e":"E","f":"F","g":"G","settings":"S"}}]"#;
    let apps = App::parse(input).unwrap();
    let keys: Vec<_> = apps[0].actions().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["settings", "a", "b", "c", "d", "e", "f", "g"]);
    assert_eq!(apps[0].actions().nth(6).unwrap().1, "F");
    let inactive = App::parse(&input.replace("ready", "duplicate")).unwrap();
    assert!(inactive[0].settings().is_none() && inactive[0].actions().next().is_none());
}
