use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc::Sender,
    thread,
    time::Duration,
};

use serde_json::Value;

use crate::{
    config::ScriptProtocol,
    modules::{ModuleUpdate, TagMap, TagValue},
};

pub fn parse_json_line(line: &str) -> Option<TagMap> {
    let value: Value = serde_json::from_str(line).ok()?;
    let object = value.as_object()?;
    let mut tags = TagMap::new();
    for (key, value) in object {
        let tag = match value {
            Value::String(value) => TagValue::String(value.clone()),
            Value::Number(value) => TagValue::Number(value.as_f64().unwrap_or(0.0)),
            Value::Bool(value) => TagValue::Bool(*value),
            _ => continue,
        };
        tags.insert(key.clone(), tag);
    }
    Some(tags)
}

pub fn run_continuous(
    id: usize,
    command: Vec<String>,
    protocol: ScriptProtocol,
    sender: Sender<ModuleUpdate>,
) {
    loop {
        let Some((program, args)) = command.split_first() else {
            return;
        };
        let Ok(mut child) = Command::new(program)
            .args(args)
            .stdout(Stdio::piped())
            .spawn()
        else {
            thread::sleep(Duration::from_secs(5));
            continue;
        };
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            match protocol {
                ScriptProtocol::JsonLines => {
                    for line in reader.lines().map_while(Result::ok) {
                        if let Some(tags) = parse_json_line(&line) {
                            let _ = sender.send(ModuleUpdate {
                                id,
                                tags,
                                foreground: None,
                                background: None,
                                underline: None,
                                clear_background: false,
                                clear_underline: false,
                                workspace_active: false,
                            });
                        }
                    }
                }
                ScriptProtocol::Yambar => {
                    let mut transaction = Vec::new();
                    for line in reader.lines().map_while(Result::ok) {
                        if line.trim().is_empty() {
                            if let Some(tags) = parse_yambar_transaction(&transaction) {
                                let _ = sender.send(ModuleUpdate {
                                    id,
                                    tags,
                                    foreground: None,
                                    background: None,
                                    underline: None,
                                    clear_background: false,
                                    clear_underline: false,
                                    workspace_active: false,
                                });
                            }
                            transaction.clear();
                        } else {
                            transaction.push(line);
                        }
                    }
                }
            }
        }
        let _ = child.wait();
        thread::sleep(Duration::from_secs(1));
    }
}

pub fn run_once(command: &[String], protocol: ScriptProtocol) -> Option<TagMap> {
    let (program, args) = command.split_first()?;
    let output = Command::new(program).args(args).output().ok()?;
    let output = String::from_utf8_lossy(&output.stdout);
    match protocol {
        ScriptProtocol::JsonLines => output.lines().find_map(parse_json_line),
        ScriptProtocol::Yambar => {
            let lines = output.lines().map(str::to_string).collect::<Vec<_>>();
            parse_yambar_transaction(&lines)
        }
    }
}

pub fn parse_yambar_transaction(lines: &[String]) -> Option<TagMap> {
    let mut tags = TagMap::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '|');
        let name = parts.next()?;
        let kind = parts.next()?;
        let value = parts.next()?;
        let tag = match kind {
            "string" => TagValue::String(value.to_string()),
            "int" | "float" => TagValue::Number(value.parse().ok()?),
            "bool" => TagValue::Bool(match value {
                "true" => true,
                "false" => false,
                _ => return None,
            }),
            kind if kind.starts_with("range:") => TagValue::Number(value.parse().ok()?),
            _ => return None,
        };
        tags.insert(name.to_string(), tag);
    }
    if tags.is_empty() {
        None
    } else {
        Some(tags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_line_tags() {
        let tags = parse_json_line(r#"{"text":"hello","n":2,"ok":true,"ignored":[]}"#).unwrap();
        assert_eq!(
            tags.get("text"),
            Some(&TagValue::String("hello".to_string()))
        );
        assert_eq!(tags.get("n"), Some(&TagValue::Number(2.0)));
        assert_eq!(tags.get("ok"), Some(&TagValue::Bool(true)));
        assert!(!tags.contains_key("ignored"));
    }

    #[test]
    fn rejects_non_object_json() {
        assert!(parse_json_line("[1,2,3]").is_none());
    }

    #[test]
    fn parses_yambar_transaction() {
        let tags = parse_yambar_transaction(&[
            "layout|string|EN".to_string(),
            "volume|int|42".to_string(),
            "muted|bool|false".to_string(),
            "".to_string(),
        ])
        .unwrap();
        assert_eq!(
            tags.get("layout"),
            Some(&TagValue::String("EN".to_string()))
        );
        assert_eq!(tags.get("volume"), Some(&TagValue::Number(42.0)));
        assert_eq!(tags.get("muted"), Some(&TagValue::Bool(false)));
    }
}
