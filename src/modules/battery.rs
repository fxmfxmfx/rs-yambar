use std::{
    fs,
    path::{Component, Path},
};

use super::{TagMap, TagValue};

pub fn read_tags(device: &str) -> TagMap {
    read_tags_at(Path::new("/sys/class/power_supply"), device).unwrap_or_default()
}

fn read_tags_at(root: &Path, device: &str) -> Option<TagMap> {
    if device != "auto" {
        // A device is a power supply name, not an arbitrary filesystem path.
        let mut components = Path::new(device).components();
        if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
            return None;
        }
        return battery_tags(&root.join(device));
    }

    let mut paths: Vec<_> = fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort_unstable();
    paths.into_iter().find_map(|path| {
        if read_field(&path, "scope").as_deref() == Some("Device") {
            return None;
        }
        battery_tags(&path)
    })
}

fn read_field(path: &Path, field: &str) -> Option<String> {
    Some(fs::read_to_string(path.join(field)).ok()?.trim().to_owned())
}

fn read_number(path: &Path, field: &str) -> Option<f64> {
    read_field(path, field)?
        .parse::<u64>()
        .ok()
        .map(|n| n as f64)
}

fn capacity(path: &Path) -> Option<f64> {
    let percent = read_number(path, "capacity").or_else(|| {
        for (now, full) in [("energy_now", "energy_full"), ("charge_now", "charge_full")] {
            if let (Some(now), Some(full)) = (read_number(path, now), read_number(path, full)) {
                if full > 0.0 {
                    return Some(now / full * 100.0);
                }
            }
        }
        None
    })?;
    Some(percent.clamp(0.0, 100.0))
}

fn battery_tags(path: &Path) -> Option<TagMap> {
    if read_field(path, "type").as_deref() != Some("Battery")
        || read_field(path, "present").as_deref() == Some("0")
    {
        return None;
    }
    let percent = capacity(path)?;
    let status = read_field(path, "status").unwrap_or_else(|| "Unknown".to_owned());
    let charging = status == "Charging";
    let name = path.file_name()?.to_str()?.to_owned();
    Some(TagMap::from([
        ("name".to_owned(), TagValue::String(name)),
        ("capacity".to_owned(), TagValue::Number(percent)),
        ("percent".to_owned(), TagValue::Number(percent)),
        ("charging".to_owned(), TagValue::Bool(charging)),
        ("status".to_owned(), TagValue::String(status)),
        (
            "text".to_owned(),
            TagValue::String(format!("{percent:.0}%")),
        ),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(root: &Path, name: &str, fields: &[(&str, &str)]) {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        for (field, value) in fields {
            fs::write(path.join(field), value).unwrap();
        }
    }

    #[test]
    fn auto_selects_present_system_battery_and_supports_explicit_device() {
        let root = tempfile::tempdir().unwrap();
        supply(root.path(), "AC", &[("type", "Mains"), ("online", "1")]);
        supply(
            root.path(),
            "BAT0",
            &[("type", "Battery"), ("present", "0"), ("capacity", "0")],
        );
        supply(
            root.path(),
            "BAT1",
            &[
                ("type", "Battery"),
                ("capacity", "72\n"),
                ("status", "Charging\n"),
            ],
        );
        supply(
            root.path(),
            "BAT2",
            &[
                ("type", "Battery"),
                ("capacity", "20"),
                ("status", "Discharging"),
            ],
        );
        supply(
            root.path(),
            "A-mouse",
            &[("type", "Battery"), ("scope", "Device"), ("capacity", "90")],
        );

        let tags = read_tags_at(root.path(), "auto").unwrap();
        assert_eq!(tags["name"], TagValue::String("BAT1".into()));
        assert_eq!(tags["capacity"], TagValue::Number(72.0));
        assert_eq!(tags["percent"], TagValue::Number(72.0));
        assert_eq!(tags["status"], TagValue::String("Charging".into()));
        assert_eq!(tags["charging"], TagValue::Bool(true));
        assert_eq!(tags["text"], TagValue::String("72%".into()));
        assert_eq!(
            read_tags_at(root.path(), "BAT2").unwrap()["charging"],
            TagValue::Bool(false)
        );
        assert_eq!(
            read_tags_at(root.path(), "A-mouse").unwrap()["percent"],
            TagValue::Number(90.0)
        );
    }

    #[test]
    fn calculates_capacity_from_energy_or_charge_when_needed() {
        let root = tempfile::tempdir().unwrap();
        supply(
            root.path(),
            "BAT0",
            &[
                ("type", "Battery"),
                ("energy_now", "12000"),
                ("energy_full", "30000"),
            ],
        );
        supply(
            root.path(),
            "BAT1",
            &[
                ("type", "Battery"),
                ("energy_full", "0"),
                ("charge_now", "3000"),
                ("charge_full", "4000"),
            ],
        );
        assert_eq!(
            read_tags_at(root.path(), "BAT0").unwrap()["percent"],
            TagValue::Number(40.0)
        );
        assert_eq!(
            read_tags_at(root.path(), "BAT1").unwrap()["percent"],
            TagValue::Number(75.0)
        );
    }

    #[test]
    fn missing_or_invalid_battery_does_not_report_zero_percent() {
        let root = tempfile::tempdir().unwrap();
        supply(
            root.path(),
            "BAT0",
            &[("type", "Battery"), ("capacity", "invalid")],
        );
        assert!(read_tags_at(root.path(), "auto").is_none());
        assert!(read_tags_at(root.path(), "BAT1").is_none());
        assert!(read_tags_at(root.path(), "../BAT0").is_none());
    }
}
