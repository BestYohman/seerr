//! Messages to the screen and to config/logs, in Seerr's two formats: a text
//! log (seerr-DATE.log) and the JSON lines the Logs page reads
//! (.machinelogs-DATE.json).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value, json};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

/// A file that starts again each day and keeps a few days
struct Daily {
    folder: PathBuf,
    prefix: &'static str,
    suffix: &'static str,
    link: &'static str,
    keep_days: i64,
    open: Option<(String, File)>,
}

impl Daily {
    fn write(&mut self, date: &str, line: &str) {
        if self.open.as_ref().is_none_or(|(d, _)| d != date) {
            let path = self
                .folder
                .join(format!("{}{date}{}", self.prefix, self.suffix));
            self.open = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .ok()
                .map(|f| (date.to_string(), f));
            self.link_to(&path);
            self.clean_up();
        }
        if let Some((_, f)) = self.open.as_mut() {
            let _ = f.write_all(line.as_bytes());
            let _ = f.write_all(b"\n");
        }
    }

    /// Points seerr.log and .machinelogs.json at today's file where the system allows links
    fn link_to(&self, path: &Path) {
        #[cfg(unix)]
        {
            let link = self.folder.join(self.link);
            let _ = std::fs::remove_file(&link);
            let _ = std::os::unix::fs::symlink(path, &link);
        }
        #[cfg(not(unix))]
        let _ = (path, self.link);
    }

    fn clean_up(&self) {
        let Ok(entries) = std::fs::read_dir(&self.folder) else {
            return;
        };
        let cutoff = std::time::SystemTime::now()
            - std::time::Duration::from_secs((self.keep_days.max(1) as u64 + 1) * 86_400);
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(self.prefix)
                && name != self.link
                && e.metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|m| m < cutoff)
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

struct Files {
    text: Mutex<Daily>,
    machine: Mutex<Daily>,
}

#[derive(Default)]
struct Fields {
    message: String,
    label: Option<String>,
    data: Map<String, Value>,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, json!(value));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.put(field, json!(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.put(field, json!(value));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.put(field, json!(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.put(field, json!(value));
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field, json!(format!("{value:?}")));
    }
}

impl Fields {
    fn put(&mut self, field: &Field, value: Value) {
        match field.name() {
            "message" => {
                self.message = value
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| value.to_string())
            }
            "label" => {
                self.label = Some(
                    value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| value.to_string()),
                )
            }
            // slider.type = 1 is written as {"slider":{"type":1}}
            name if name.contains('.') => {
                let mut parts = name.split('.').peekable();
                let mut at = &mut self.data;
                while let Some(part) = parts.next() {
                    if parts.peek().is_none() {
                        at.insert(part.to_string(), value);
                        break;
                    }
                    let next = at
                        .entry(part.to_string())
                        .or_insert_with(|| Value::Object(Map::new()));
                    if !next.is_object() {
                        *next = Value::Object(Map::new());
                    }
                    at = next.as_object_mut().expect("an object");
                }
            }
            name => {
                self.data.insert(name.to_string(), value);
            }
        }
    }
}

struct SeerrLayer {
    files: Option<Files>,
}

fn level_name(level: &Level) -> &'static str {
    match *level {
        Level::ERROR => "error",
        Level::WARN => "warn",
        Level::INFO => "info",
        _ => "debug",
    }
}

impl<S: Subscriber> Layer<S> for SeerrLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let level = level_name(event.metadata().level());
        let now = time::OffsetDateTime::now_utc();
        let timestamp = crate::db::iso(&crate::db::format_time(now));
        let label = fields.label.clone().or_else(|| {
            let target = event.metadata().target();
            (!target.starts_with("seerr"))
                .then(|| target.split("::").next().unwrap_or(target).to_string())
        });
        let mut text = format!(
            "{timestamp} [{level}]{}: {} ",
            label.as_ref().map(|l| format!("[{l}]")).unwrap_or_default(),
            fields.message
        );
        if !fields.data.is_empty() {
            text.push_str(&Value::Object(fields.data.clone()).to_string());
        }
        println!("{text}");
        let Some(files) = &self.files else { return };
        let date = format!(
            "{:04}-{:02}-{:02}",
            now.year(),
            now.month() as u8,
            now.day()
        );
        if let Ok(mut t) = files.text.lock() {
            t.write(&date, &text);
        }
        let mut machine = Map::new();
        machine.insert("level".into(), json!(level));
        machine.insert("message".into(), json!(fields.message));
        if let Some(l) = &label {
            machine.insert("label".into(), json!(l));
        }
        for (k, v) in fields.data {
            machine.insert(k, v);
        }
        machine.insert("timestamp".into(), json!(timestamp));
        if let Ok(mut m) = files.machine.lock() {
            m.write(&date, &sorted(Value::Object(machine)).to_string());
        }
    }
}

/// Keys in alphabetical order at every level, as safe-stable-stringify writes them
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Value::Array(list) => Value::Array(list.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// Starts logging; returns nothing to keep, files are written as messages come
pub fn init(config: &Path) -> Option<()> {
    let level = std::env::var("LOG_LEVEL")
        .unwrap_or_else(|_| "debug".into())
        .to_lowercase();
    let filter = EnvFilter::try_new(format!("warn,seerr={level}"))
        .unwrap_or_else(|_| EnvFilter::new("info"));
    let folder = config.join("logs");
    let files = std::fs::create_dir_all(&folder).ok().map(|_| Files {
        text: Mutex::new(Daily {
            folder: folder.clone(),
            prefix: "seerr-",
            suffix: ".log",
            link: "seerr.log",
            keep_days: 7,
            open: None,
        }),
        machine: Mutex::new(Daily {
            folder: folder.clone(),
            prefix: ".machinelogs-",
            suffix: ".json",
            link: ".machinelogs.json",
            keep_days: 1,
            open: None,
        }),
    });
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(SeerrLayer { files })
        .try_init();
    Some(())
}

/// The JSON log file the Logs page reads: the link, or the newest day
pub fn machine_log_file(config: &Path) -> PathBuf {
    let folder = config.join("logs");
    let link = folder.join(".machinelogs.json");
    if link.exists() {
        return link;
    }
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(&folder) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(".machinelogs-") && name.contains(".json") {
                let modified = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                if newest.as_ref().is_none_or(|(t, _)| modified > *t) {
                    newest = Some((modified, e.path()));
                }
            }
        }
    }
    newest.map(|(_, p)| p).unwrap_or(link)
}
