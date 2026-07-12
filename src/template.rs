use crate::{
    error::{BarError, Result},
    modules::{TagMap, TagValue},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    segments: Vec<Segment>,
}

#[derive(Debug, Clone, PartialEq)]
enum Segment {
    Literal(String),
    Placeholder {
        name: String,
        precision: Option<usize>,
    },
}

impl Template {
    pub fn parse(input: &str) -> Result<Self> {
        let mut segments = Vec::new();
        let mut rest = input;
        while let Some(start) = rest.find('{') {
            let (literal, tail) = rest.split_at(start);
            if !literal.is_empty() {
                segments.push(Segment::Literal(literal.to_string()));
            }
            let Some(end) = tail.find('}') else {
                return Err(BarError::Template(format!(
                    "unclosed placeholder in '{input}'"
                )));
            };
            let spec = &tail[1..end];
            if spec.is_empty() {
                return Err(BarError::Template("empty placeholder".to_string()));
            }
            segments.push(parse_placeholder(spec)?);
            rest = &tail[end + 1..];
        }
        if !rest.is_empty() {
            segments.push(Segment::Literal(rest.to_string()));
        }
        Ok(Self { segments })
    }

    pub fn render(&self, tags: &TagMap) -> String {
        let mut output = String::new();
        for segment in &self.segments {
            match segment {
                Segment::Literal(value) => output.push_str(value),
                Segment::Placeholder { name, precision } => {
                    if let Some(value) = tags.get(name) {
                        output.push_str(&format_tag(value, *precision));
                    }
                }
            }
        }
        output
    }
}

fn parse_placeholder(spec: &str) -> Result<Segment> {
    if let Some((name, fmt)) = spec.split_once(':') {
        if let Some(precision) = fmt
            .strip_prefix('.')
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|_| fmt.ends_with(|c: char| c.is_ascii_digit()))
        {
            Ok(Segment::Placeholder {
                name: name.to_string(),
                precision: Some(precision),
            })
        } else if fmt.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            Ok(Segment::Placeholder {
                name: format!("{name}_{fmt}"),
                precision: None,
            })
        } else {
            Err(BarError::Template(format!(
                "unsupported format '{{{spec}}}'"
            )))
        }
    } else {
        Ok(Segment::Placeholder {
            name: spec.to_string(),
            precision: None,
        })
    }
}

fn format_tag(value: &TagValue, precision: Option<usize>) -> String {
    match (value, precision) {
        (TagValue::Number(value), Some(0)) => format!("{value:.0}"),
        (TagValue::Number(value), Some(1)) => format!("{value:.1}"),
        (TagValue::Number(value), Some(2)) => format!("{value:.2}"),
        (TagValue::Number(value), Some(3)) => format!("{value:.3}"),
        (TagValue::Number(value), Some(_)) => value.to_string(),
        (TagValue::Number(value), None) => trim_float(*value),
        (TagValue::String(value), _) => value.clone(),
        (TagValue::Bool(value), _) => value.to_string(),
    }
}

fn trim_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

pub fn substitute_command(input: &str, tags: &TagMap) -> Result<String> {
    Template::parse(input).map(|template| template.render(tags))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::TagValue;

    #[test]
    fn renders_literal_and_placeholders() {
        let tags = TagMap::from([
            ("usage".to_string(), TagValue::Number(12.4)),
            ("name".to_string(), TagValue::String("cpu".to_string())),
        ]);
        let template = Template::parse("{name} {usage:.0}%").unwrap();
        assert_eq!(template.render(&tags), "cpu 12%");
    }

    #[test]
    fn renders_yambar_unit_placeholders_from_alias_tags() {
        let tags = TagMap::from([("used_mb".to_string(), TagValue::Number(768.0))]);
        let template = Template::parse("{used:mb}M").unwrap();
        assert_eq!(template.render(&tags), "768M");
    }

    #[test]
    fn missing_tags_render_empty() {
        let template = Template::parse("wifi {ssid}").unwrap();
        assert_eq!(template.render(&TagMap::new()), "wifi ");
    }

    #[test]
    fn rejects_unclosed_placeholder() {
        assert!(Template::parse("CPU {usage").is_err());
    }
}
