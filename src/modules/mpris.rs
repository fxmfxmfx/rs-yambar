use std::process::Command;

use super::{TagMap, TagValue};

// Keep metadata in one request. A unit separator avoids ambiguity from ordinary
// punctuation and multiline song titles.
const FORMAT: &str = "{{playerName}}\x1f{{status}}\x1f{{artist}}\x1f{{title}}\x1f{{album}}";

pub fn read_tags(player: &str) -> TagMap {
    let mut command = Command::new("playerctl");
    if player != "auto" {
        command.arg("--player").arg(player);
    }
    let Ok(output) = command.args(["metadata", "--format", FORMAT]).output() else {
        return TagMap::new();
    };
    if !output.status.success() {
        return TagMap::new();
    }
    parse_tags(&String::from_utf8_lossy(&output.stdout)).unwrap_or_default()
}

fn parse_tags(output: &str) -> Option<TagMap> {
    let mut fields = output.strip_suffix('\n').unwrap_or(output).split('\x1f');
    let player = fields.next()?;
    let status = fields.next()?;
    let artist = fields.next()?;
    let title = fields.next()?;
    let album = fields.next()?;
    if player.is_empty() || fields.next().is_some() {
        return None;
    }

    let text = match (artist.is_empty(), title.is_empty()) {
        (false, false) => format!("{artist} - {title}"),
        (_, false) => title.to_owned(),
        (false, true) => artist.to_owned(),
        (true, true) => String::new(),
    };
    Some(TagMap::from([
        ("player".to_owned(), TagValue::String(player.to_owned())),
        ("status".to_owned(), TagValue::String(status.to_owned())),
        ("playing".to_owned(), TagValue::Bool(status == "Playing")),
        ("artist".to_owned(), TagValue::String(artist.to_owned())),
        ("title".to_owned(), TagValue::String(title.to_owned())),
        ("album".to_owned(), TagValue::String(album.to_owned())),
        ("text".to_owned(), TagValue::String(text)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_player_metadata_with_punctuation_and_line_breaks() {
        let tags = parse_tags("spotify\x1fPlaying\x1fA | B\x1fTrack\nTitle\x1fAlbum\n").unwrap();
        assert_eq!(tags["player"], TagValue::String("spotify".into()));
        assert_eq!(tags["status"], TagValue::String("Playing".into()));
        assert_eq!(tags["playing"], TagValue::Bool(true));
        assert_eq!(tags["artist"], TagValue::String("A | B".into()));
        assert_eq!(tags["title"], TagValue::String("Track\nTitle".into()));
        assert_eq!(tags["album"], TagValue::String("Album".into()));
        assert_eq!(
            tags["text"],
            TagValue::String("A | B - Track\nTitle".into())
        );
    }

    #[test]
    fn missing_metadata_has_no_stray_separator() {
        let tags = parse_tags("mpv\x1fPaused\x1f\x1fTitle\x1f\n").unwrap();
        assert_eq!(tags["playing"], TagValue::Bool(false));
        assert_eq!(tags["text"], TagValue::String("Title".into()));
        let tags = parse_tags("mpv\x1fStopped\x1fArtist\x1f\x1f\n").unwrap();
        assert_eq!(tags["text"], TagValue::String("Artist".into()));
        let tags = parse_tags("mpv\x1fStopped\x1f\x1f\x1f\n").unwrap();
        assert_eq!(tags["text"], TagValue::String("".into()));
    }

    #[test]
    fn rejects_empty_or_malformed_output() {
        assert!(parse_tags("").is_none());
        assert!(parse_tags("spotify\x1fPlaying").is_none());
        assert!(parse_tags("\x1fPlaying\x1fArtist\x1fTitle\x1fAlbum").is_none());
        assert!(parse_tags("spotify\x1fPlaying\x1fArtist\x1fTitle\x1fAlbum\x1fextra").is_none());
    }
}
