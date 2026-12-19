//! Minecraft's Log4j console writes independent, namespace-less XML fragments
//! interleaved with plain JVM output. Only decode them for display.
use chrono::{DateTime, TimeZone};
use std::fmt::Write;

const END: &str = "</log4j:Event>";

pub fn preview(input: &str, zone: &impl TimeZone) -> String {
    if !input.contains("<log4j:") && !input.contains(END) {
        return input.to_owned();
    }

    let mut out = String::with_capacity(input.len());
    let mut pending = None;
    let mut offset = 0;

    for line in input.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed
            .strip_prefix("<log4j:Event")
            .is_some_and(|s| s.starts_with(char::is_whitespace) || s.starts_with('>'))
        {
            // Do not let a malformed event consume the next complete one.
            if let Some(start) = pending.replace(offset) {
                out.push_str(&input[start..offset]);
            }
        }

        offset += line.len();

        if let Some(start) = pending {
            if trimmed.ends_with(END) {
                let fragment = &input[start..offset];
                if !append(&mut out, fragment, zone) {
                    out.push_str(fragment);
                }

                pending = None;
            }
        } else if trimmed != END {
            // A bounded tail can begin on the message of an already open event.
            if !(trimmed.starts_with("<log4j:Message>") || trimmed.starts_with("<log4j:Throwable>"))
                || !append(&mut out, line, zone)
            {
                out.push_str(line);
            }
        }
    }

    if let Some(start) = pending {
        // Retain incomplete output: a crashed process might never finish the XML.
        out.push_str(&input[start..]);
    }

    out
}

fn append(out: &mut String, fragment: &str, zone: &impl TimeZone) -> bool {
    let xml = format!(r#"<log xmlns:log4j="urn:log4j">{fragment}</log>"#);
    let Ok(doc) = roxmltree::Document::parse(&xml) else {
        return false;
    };

    let mut elements = doc.root_element().children().filter(|n| n.is_element());

    let Some(root) = elements.next() else {
        return false;
    };

    if elements.next().is_some() {
        return false;
    }

    let mut fields = root
        .descendants()
        .filter(|n| {
            (*n == root || n.parent() == Some(root))
                && matches!(n.tag_name().name(), "Message" | "Throwable")
        })
        .peekable();

    if fields.peek().is_none() {
        return false;
    }

    if let Some(time) = root
        .attribute("timestamp")
        .and_then(|t| t.parse().ok())
        .and_then(DateTime::from_timestamp_millis)
    {
        let _ = write!(
            out,
            "[{}] ",
            time.with_timezone(zone).naive_local().format("%H:%M:%S")
        );
    }

    let thread = root.attribute("thread").unwrap_or_default();
    let level = root.attribute("level").unwrap_or_default();

    if !thread.is_empty() || !level.is_empty() {
        out.push('[');
        out.push_str(thread);

        if !thread.is_empty() && !level.is_empty() {
            out.push('/');
        }

        out.push_str(level);
        out.push_str("] ");
    }

    if let Some(logger) = root.attribute("logger").filter(|s| !s.is_empty()) {
        let _ = write!(out, "[{logger}] ");
    }

    for (i, field) in fields.enumerate() {
        if i > 0 && !out.ends_with('\n') {
            out.push('\n');
        }

        for text in field.children().filter(|n| n.is_text()) {
            out.push_str(text.text().unwrap_or_default());
        }
    }

    if fragment.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }

    true
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/log_preview.rs"]
mod tests;
