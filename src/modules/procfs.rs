use std::{
    ffi::{CStr, CString},
    fs,
    mem::MaybeUninit,
};

use crate::modules::{TagMap, TagValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSample {
    idle: u64,
    total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkSample {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

pub fn parse_cpu_sample(input: &str) -> Option<CpuSample> {
    let line = input.lines().find(|line| line.starts_with("cpu "))?;
    let values = line
        .split_whitespace()
        .skip(1)
        .filter_map(|part| part.parse::<u64>().ok())
        .collect::<Vec<_>>();
    if values.len() < 4 {
        return None;
    }
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    let total = values.iter().sum();
    Some(CpuSample { idle, total })
}

pub fn cpu_usage(previous: CpuSample, current: CpuSample) -> f64 {
    let idle = current.idle.saturating_sub(previous.idle) as f64;
    let total = current.total.saturating_sub(previous.total) as f64;
    if total == 0.0 {
        0.0
    } else {
        ((total - idle) / total * 100.0).clamp(0.0, 100.0)
    }
}

pub fn parse_memory_tags(input: &str) -> Option<TagMap> {
    let mut total = None;
    let mut available = None;
    for line in input.lines() {
        let mut parts = line.split_whitespace();
        match parts.next()? {
            "MemTotal:" => total = parts.next().and_then(|value| value.parse::<f64>().ok()),
            "MemAvailable:" => available = parts.next().and_then(|value| value.parse::<f64>().ok()),
            _ => {}
        }
    }
    let total = total?;
    let available = available?;
    let used = total - available;
    let mut tags = TagMap::new();
    tags.insert("total_kib".to_string(), TagValue::Number(total));
    tags.insert("used_kib".to_string(), TagValue::Number(used));
    tags.insert(
        "used_mb".to_string(),
        TagValue::Number((used / 1024.0).round()),
    );
    tags.insert(
        "used_percent".to_string(),
        TagValue::Number(used / total * 100.0),
    );
    Some(tags)
}

pub fn parse_network_sample(input: &str, requested: &str) -> Option<NetworkSample> {
    input
        .lines()
        .skip(2)
        .filter_map(parse_network_line)
        .find(|sample| requested == "auto" && sample.name != "lo" || requested == sample.name)
}

fn parse_network_line(line: &str) -> Option<NetworkSample> {
    let (name, data) = line.split_once(':')?;
    let values = data
        .split_whitespace()
        .filter_map(|part| part.parse::<u64>().ok())
        .collect::<Vec<_>>();
    if values.len() < 16 {
        return None;
    }
    Some(NetworkSample {
        name: name.trim().to_string(),
        rx_bytes: values[0],
        tx_bytes: values[8],
    })
}

pub fn read_cpu_sample() -> std::io::Result<CpuSample> {
    Ok(parse_cpu_sample(&fs::read_to_string("/proc/stat")?)
        .unwrap_or(CpuSample { idle: 0, total: 0 }))
}

pub fn read_memory_tags() -> std::io::Result<TagMap> {
    Ok(parse_memory_tags(&fs::read_to_string("/proc/meminfo")?).unwrap_or_default())
}

pub fn read_network_sample(interface: &str) -> std::io::Result<NetworkSample> {
    Ok(
        parse_network_sample(&fs::read_to_string("/proc/net/dev")?, interface).unwrap_or(
            NetworkSample {
                name: interface.to_string(),
                rx_bytes: 0,
                tx_bytes: 0,
            },
        ),
    )
}

pub fn network_tags(sample: &NetworkSample) -> TagMap {
    TagMap::from([
        ("name".to_string(), TagValue::String(sample.name.clone())),
        (
            "rx_bytes".to_string(),
            TagValue::Number(sample.rx_bytes as f64),
        ),
        (
            "tx_bytes".to_string(),
            TagValue::Number(sample.tx_bytes as f64),
        ),
        ("rx_rate".to_string(), TagValue::String("0 B".to_string())),
        ("tx_rate".to_string(), TagValue::String("0 B".to_string())),
    ])
}

pub fn format_bytes_per_second(bytes: u64, seconds: f64) -> String {
    let rate = bytes as f64 / seconds.max(0.001);
    if rate >= 1024.0 * 1024.0 {
        format!("{:.1} MiB", rate / 1024.0 / 1024.0)
    } else if rate >= 1024.0 {
        format!("{:.1} KiB", rate / 1024.0)
    } else {
        format!("{rate:.0} B")
    }
}

pub fn clock_tags(time_format: &str, date_format: &str, utc: bool) -> TagMap {
    let time = format_clock(time_format, utc).unwrap_or_default();
    let date = format_clock(date_format, utc).unwrap_or_default();
    TagMap::from([
        ("time".to_string(), TagValue::String(time)),
        ("date".to_string(), TagValue::String(date)),
    ])
}

fn format_clock(format: &str, utc: bool) -> Option<String> {
    let format = CString::new(format).ok()?;
    let mut now: libc::time_t = 0;
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    let mut buffer = [0_u8; 256];

    unsafe {
        libc::time(&mut now);
        let tm = if utc {
            libc::gmtime_r(&now, tm.as_mut_ptr())
        } else {
            libc::localtime_r(&now, tm.as_mut_ptr())
        };
        if tm.is_null() {
            return None;
        }
        let len = libc::strftime(
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            format.as_ptr(),
            tm,
        );
        if len == 0 {
            None
        } else {
            Some(
                CStr::from_ptr(buffer.as_ptr().cast())
                    .to_string_lossy()
                    .into_owned(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_cpu_usage_from_proc_stat_samples() {
        let a = parse_cpu_sample("cpu  100 0 100 800 0 0 0 0\n").unwrap();
        let b = parse_cpu_sample("cpu  150 0 150 900 0 0 0 0\n").unwrap();
        assert_eq!(cpu_usage(a, b), 50.0);
    }

    #[test]
    fn parses_memory_available() {
        let tags = parse_memory_tags("MemTotal: 1000 kB\nMemAvailable: 250 kB\n").unwrap();
        assert_eq!(tags.get("used_percent"), Some(&TagValue::Number(75.0)));
    }

    #[test]
    fn memory_tags_include_used_megabytes() {
        let tags = parse_memory_tags("MemTotal: 2097152 kB\nMemAvailable: 1048576 kB\n").unwrap();
        assert_eq!(tags.get("used_mb"), Some(&TagValue::Number(1024.0)));
    }

    #[test]
    fn parses_network_sample() {
        let input = "Inter-| Receive | Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n eth0: 1024 0 0 0 0 0 0 0 2048 0 0 0 0 0 0 0\n";
        let sample = parse_network_sample(input, "auto").unwrap();
        assert_eq!(sample.name, "eth0");
        assert_eq!(sample.rx_bytes, 1024);
        assert_eq!(sample.tx_bytes, 2048);
    }

    #[test]
    fn formats_clock_with_strftime_syntax() {
        let tags = clock_tags("%H:%M", "%d.%m", true);
        let Some(TagValue::String(value)) = tags.get("time") else {
            panic!("missing time tag");
        };
        assert_eq!(value.len(), 5);
        assert!(value.contains(':'));
        let Some(TagValue::String(value)) = tags.get("date") else {
            panic!("missing date tag");
        };
        assert_eq!(value.len(), 5);
        assert!(value.contains('.'));
    }
}
