use std::collections::VecDeque;
use std::sync::OnceLock;

use chrono::Utc;
use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
    Launcher,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    #[specta(type = f64)]
    pub seq: u64,
    pub timestamp_utc: String,
    pub level: LogLevel,
    pub thread: Option<String>,
    pub logger: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct LogSanitizer {
    secrets: Vec<(String, &'static str)>,
}

impl LogSanitizer {
    pub fn new(session: &str, access_token: &str, uuid: &str) -> Self {
        let mut secrets = Vec::new();
        for (val, placeholder) in [
            (session, "<SESSION ID>"),
            (access_token, "<ACCESS TOKEN>"),
            (uuid, "<PROFILE ID>"),
        ] {
            if !val.is_empty() && val != "-" && val != "0" {
                secrets.push((val.to_string(), placeholder));
            }
        }
        Self { secrets }
    }

    pub fn redact(&self, line: &str) -> String {
        let mut out = line.to_string();
        for (secret, placeholder) in &self.secrets {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), placeholder);
            }
        }
        out
    }
}

/// Anonymizes exported logs before sharing (Windows user paths, session IDs, OAuth tokens).
pub fn anonymize_log_text(raw: &str) -> String {
    static WIN_BACKSLASH: OnceLock<Regex> = OnceLock::new();
    static WIN_SLASH: OnceLock<Regex> = OnceLock::new();
    static SESSION_ID: OnceLock<Regex> = OnceLock::new();
    static REFRESH_TOK: OnceLock<Regex> = OnceLock::new();
    static DEVICE_CODE: OnceLock<Regex> = OnceLock::new();

    let r1 = WIN_BACKSLASH
        .get_or_init(|| Regex::new(r"(?i)([A-Z]:\\Users\\)[^\\/\r\n]+").expect("valid regex"));
    let r2 = WIN_SLASH
        .get_or_init(|| Regex::new(r"(?i)([A-Z]:/Users/)[^\\/\r\n]+").expect("valid regex"));
    let r3 = SESSION_ID
        .get_or_init(|| Regex::new(r"(?i)\(Session ID is [^)]+\)").expect("valid regex"));
    let r4 = REFRESH_TOK
        .get_or_init(|| Regex::new(r#"(?i)new refresh token:\s*"[^"]+""#).expect("valid regex"));
    let r5 = DEVICE_CODE
        .get_or_init(|| Regex::new(r#"(?i)"device_code"\s*:\s*"[^"]+""#).expect("valid regex"));

    let s = r1.replace_all(raw, "${1}<USER>");
    let s = r2.replace_all(&s, "${1}<USER>");
    let s = r3.replace_all(&s, "(Session ID is <SESSION ID>)");
    let s = r4.replace_all(&s, r#"new refresh token: "<REDACTED>""#);
    let s = r5.replace_all(&s, r#""device_code": "<REDACTED>""#);
    s.into_owned()
}

pub struct LogRingBuffer {
    max_lines: usize,
    entries: VecDeque<LogEntry>,
    next_seq: u64,
}

impl LogRingBuffer {
    pub fn new(max_lines: usize) -> Self {
        Self {
            max_lines: max_lines.max(1),
            entries: VecDeque::with_capacity(max_lines.min(1024)),
            next_seq: 1,
        }
    }

    pub fn push(
        &mut self,
        level: LogLevel,
        thread: Option<String>,
        logger: Option<String>,
        message: String,
    ) -> LogEntry {
        let entry = LogEntry {
            seq: self.next_seq,
            timestamp_utc: Utc::now().to_rfc3339(),
            level,
            thread,
            logger,
            message,
        };
        self.next_seq += 1;
        if self.entries.len() >= self.max_lines {
            self.entries.pop_front();
        }
        self.entries.push_back(entry.clone());
        entry
    }

    pub fn recent(&self, limit: usize) -> Vec<LogEntry> {
        let take = limit.min(self.entries.len());
        self.entries
            .iter()
            .skip(self.entries.len().saturating_sub(take))
            .cloned()
            .collect()
    }

    pub fn format_all(&self) -> String {
        let mut out = String::new();
        for e in &self.entries {
            let level = format!("{:?}", e.level).to_uppercase();
            match (&e.thread, &e.logger) {
                (Some(t), Some(l)) => {
                    out.push_str(&format!("[{}] [{t}/{level}] [{l}]: {}\n", e.timestamp_utc, e.message));
                }
                (Some(t), None) => {
                    out.push_str(&format!("[{}] [{t}/{level}]: {}\n", e.timestamp_utc, e.message));
                }
                _ => {
                    out.push_str(&format!("[{}] [{level}]: {}\n", e.timestamp_utc, e.message));
                }
            }
        }
        out
    }
}

/// Stateful per-stream log parser supporting Log4j XML events and plain-text heuristics.
pub struct StreamLogParser {
    xml_buffer: String,
    in_xml_event: bool,
    last_level: LogLevel,
    default_level: LogLevel,
}

impl StreamLogParser {
    pub fn new(default_level: LogLevel) -> Self {
        Self {
            xml_buffer: String::new(),
            in_xml_event: false,
            last_level: default_level,
            default_level,
        }
    }

    pub fn feed_line(&mut self, line: &str) -> Option<(LogLevel, Option<String>, Option<String>, String)> {
        let trimmed = line.trim();
        if self.in_xml_event || trimmed.starts_with("<log4j:Event") {
            self.in_xml_event = true;
            self.xml_buffer.push_str(line);
            self.xml_buffer.push('\n');
            if trimmed.contains("</log4j:Event>") {
                let block = std::mem::take(&mut self.xml_buffer);
                self.in_xml_event = false;
                if let Some(parsed) = parse_log4j_event(&block) {
                    self.last_level = parsed.0;
                    return Some(parsed);
                }
            }
            return None;
        }

        if let Some((level, thread, msg)) = parse_plain_minecraft_line(line) {
            self.last_level = level;
            return Some((level, thread, None, msg));
        }

        let level = if line.starts_with('\t') || line.starts_with("    ") {
            self.last_level
        } else if line.contains("Exception:")
            || line.contains("Throwable:")
            || line.contains("Caused by:")
            || line.contains("Exception in thread")
            || line.contains("[SEVERE]")
        {
            LogLevel::Error
        } else if line.contains("[WARNING]") {
            LogLevel::Warn
        } else {
            self.default_level
        };

        self.last_level = level;
        Some((level, None, None, line.to_string()))
    }
}

fn parse_level_str(raw: &str) -> LogLevel {
    match raw.trim().to_ascii_uppercase().as_str() {
        "TRACE" => LogLevel::Trace,
        "DEBUG" => LogLevel::Debug,
        "INFO" => LogLevel::Info,
        "WARN" | "WARNING" => LogLevel::Warn,
        "ERROR" | "SEVERE" | "STDERR" => LogLevel::Error,
        "FATAL" => LogLevel::Fatal,
        _ => LogLevel::Info,
    }
}

fn parse_plain_minecraft_line(line: &str) -> Option<(LogLevel, Option<String>, String)> {
    static MC_LINE: OnceLock<Regex> = OnceLock::new();
    let re = MC_LINE.get_or_init(|| {
        Regex::new(r"^\[[^\]]+\]\s+\[([^/\]]+)/([^\]]+)\]:?\s*(.*)$").expect("valid regex")
    });
    let caps = re.captures(line)?;
    let thread = caps.get(1).map(|m| m.as_str().to_string());
    let level = parse_level_str(caps.get(2).map(|m| m.as_str()).unwrap_or("INFO"));
    let msg = caps.get(3).map(|m| m.as_str().to_string()).unwrap_or_default();
    Some((level, thread, msg))
}

fn parse_log4j_event(xml: &str) -> Option<(LogLevel, Option<String>, Option<String>, String)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    let mut level = LogLevel::Info;
    let mut thread = None;
    let mut logger = None;
    let mut message = String::new();
    let mut in_message = false;

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name.ends_with("Event") {
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        let val = String::from_utf8_lossy(&attr.value).to_string();
                        match key.as_str() {
                            "level" => level = parse_level_str(&val),
                            "thread" => thread = Some(val),
                            "logger" => logger = Some(val),
                            _ => {}
                        }
                    }
                } else if name.ends_with("Message") || name.ends_with("Throwable") {
                    in_message = true;
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name.ends_with("Message") || name.ends_with("Throwable") {
                    in_message = false;
                }
            }
            Ok(Event::Text(e)) if in_message => {
                if let Ok(text) = e.unescape() {
                    if !message.is_empty() {
                        message.push('\n');
                    }
                    message.push_str(&text);
                }
            }
            Ok(Event::CData(e)) if in_message => {
                let text = String::from_utf8_lossy(e.as_ref());
                if !message.is_empty() {
                    message.push('\n');
                }
                message.push_str(&text);
            }
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
        buf.clear();
    }

    Some((level, thread, logger, message.trim_end().to_string()))
}
