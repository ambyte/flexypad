//! The agent's tools: they work only on the [`WorkingCopy`] of its one file.
//! Ask mode gets the reading tools, Agent mode the editing tools as well.

use std::sync::{Arc, Mutex};

use rig::tool::{Tool, ToolContext, ToolExecutionError};
use serde::Deserialize;
use serde_json::json;

use super::working_copy::WorkingCopy;

pub type SharedCopy = Arc<Mutex<WorkingCopy>>;

fn with_copy<T>(copy: &SharedCopy, f: impl FnOnce(&mut WorkingCopy) -> T) -> T {
    let mut copy = copy.lock().unwrap_or_else(|poison| poison.into_inner());
    f(&mut copy)
}

fn invalid(message: String) -> ToolExecutionError {
    ToolExecutionError::invalid_args(message)
}

pub struct ReadFile(pub SharedCopy);

#[derive(Deserialize)]
pub struct ReadArgs {
    start_line: Option<usize>,
    end_line: Option<usize>,
}

impl Tool for ReadFile {
    const NAME: &'static str = "read_file";
    type Args = ReadArgs;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        "Read lines of the file with their line numbers (`   12| text`). Without arguments \
         reads from the start; long files are returned in parts, the header says where to \
         continue. Line numbers are not part of the text."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "start_line": { "type": "integer", "description": "First line to read, from 1." },
                "end_line": { "type": "integer", "description": "Last line to read, inclusive." }
            }
        })
    }

    async fn call(&self, _: &mut ToolContext, args: ReadArgs) -> Result<String, Self::Error> {
        with_copy(&self.0, |copy| copy.read(args.start_line, args.end_line)).map_err(invalid)
    }
}

pub struct SearchFile(pub SharedCopy);

#[derive(Deserialize)]
pub struct SearchArgs {
    pattern: String,
    #[serde(default)]
    regex: bool,
    #[serde(default)]
    ignore_case: bool,
}

impl Tool for SearchFile {
    const NAME: &'static str = "search_file";
    type Args = SearchArgs;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        "Find the lines of the file that contain a text or match a regular expression; \
         returns them with their line numbers."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "Text or regular expression to find." },
                "regex": { "type": "boolean", "description": "Treat the pattern as a regular expression (Rust syntax)." },
                "ignore_case": { "type": "boolean", "description": "Ignore letter case." }
            },
            "required": ["pattern"]
        })
    }

    async fn call(&self, _: &mut ToolContext, args: SearchArgs) -> Result<String, Self::Error> {
        with_copy(&self.0, |copy| {
            copy.search(&args.pattern, args.regex, args.ignore_case)
        })
        .map_err(invalid)
    }
}

pub struct ReplaceText(pub SharedCopy);

#[derive(Deserialize)]
pub struct ReplaceArgs {
    old_text: String,
    new_text: String,
    #[serde(default)]
    replace_all: bool,
}

impl Tool for ReplaceText {
    const NAME: &'static str = "replace_text";
    type Args = ReplaceArgs;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        "Replace an exact piece of the file with new text. old_text must match the file \
         exactly (whitespace and indentation included, without line numbers) and occur once, \
         unless replace_all is set. Prefer this for most edits."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "old_text": { "type": "string", "description": "The exact text to replace." },
                "new_text": { "type": "string", "description": "The text to put in its place; may be empty to delete." },
                "replace_all": { "type": "boolean", "description": "Replace every occurrence instead of requiring one." }
            },
            "required": ["old_text", "new_text"]
        })
    }

    async fn call(&self, _: &mut ToolContext, args: ReplaceArgs) -> Result<String, Self::Error> {
        with_copy(&self.0, |copy| {
            copy.replace(&args.old_text, &args.new_text, args.replace_all)
        })
        .map(|count| format!("Replaced {count} occurrence(s)."))
        .map_err(invalid)
    }
}

pub struct InsertLines(pub SharedCopy);

#[derive(Deserialize)]
pub struct InsertArgs {
    line: usize,
    text: String,
}

impl Tool for InsertLines {
    const NAME: &'static str = "insert_lines";
    type Args = InsertArgs;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        "Insert lines before the given line number; the number after the last line appends \
         to the end of the file."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "line": { "type": "integer", "description": "Insert before this line (from 1)." },
                "text": { "type": "string", "description": "The lines to insert." }
            },
            "required": ["line", "text"]
        })
    }

    async fn call(&self, _: &mut ToolContext, args: InsertArgs) -> Result<String, Self::Error> {
        with_copy(&self.0, |copy| {
            copy.insert(args.line, &args.text)
                .map(|()| format!("Inserted. The file now has {} lines.", copy.line_count()))
        })
        .map_err(invalid)
    }
}

pub struct DeleteLines(pub SharedCopy);

#[derive(Deserialize)]
pub struct DeleteArgs {
    start_line: usize,
    end_line: usize,
}

impl Tool for DeleteLines {
    const NAME: &'static str = "delete_lines";
    type Args = DeleteArgs;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        "Delete a range of lines, both ends included.".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "start_line": { "type": "integer", "description": "First line to delete, from 1." },
                "end_line": { "type": "integer", "description": "Last line to delete, inclusive." }
            },
            "required": ["start_line", "end_line"]
        })
    }

    async fn call(&self, _: &mut ToolContext, args: DeleteArgs) -> Result<String, Self::Error> {
        with_copy(&self.0, |copy| copy.delete(args.start_line, args.end_line))
            .map(|count| format!("Deleted {count} line(s)."))
            .map_err(invalid)
    }
}

pub struct WriteFile(pub SharedCopy);

#[derive(Deserialize)]
pub struct WriteArgs {
    content: String,
}

impl Tool for WriteFile {
    const NAME: &'static str = "write_file";
    type Args = WriteArgs;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        "Replace the whole file with new content. Use only for a new or small file or a \
         complete rewrite; prefer replace_text for changes."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "content": { "type": "string", "description": "The complete new content of the file." }
            },
            "required": ["content"]
        })
    }

    async fn call(&self, _: &mut ToolContext, args: WriteArgs) -> Result<String, Self::Error> {
        Ok(with_copy(&self.0, |copy| {
            copy.write(&args.content);
            format!("Written. The file now has {} lines.", copy.line_count())
        }))
    }
}

/// Short description of a tool call for the chat: what the agent is doing.
pub fn describe_call(name: &str, args: &serde_json::Map<String, serde_json::Value>) -> String {
    let number = |key: &str| args.get(key).and_then(|value| value.as_u64());
    let text = |key: &str| {
        args.get(key)
            .and_then(|value| value.as_str())
            .map(|text| preview(text.lines().next().unwrap_or_default(), text.len(), 60))
            .unwrap_or_default()
    };
    match name {
        ReadFile::NAME => match (number("start_line"), number("end_line")) {
            (Some(start), Some(end)) => format!("{start}–{end}"),
            (Some(start), None) => format!("{start}–"),
            _ => String::new(),
        },
        SearchFile::NAME => text("pattern"),
        ReplaceText::NAME => text("old_text"),
        InsertLines::NAME => number("line").map(|n| n.to_string()).unwrap_or_default(),
        DeleteLines::NAME => match (number("start_line"), number("end_line")) {
            (Some(start), Some(end)) => format!("{start}–{end}"),
            _ => String::new(),
        },
        WriteFile::NAME => String::new(),
        _ => {
            let json = serde_json::to_string(args).expect("tool arguments serialize as JSON");
            preview(&json, json.len(), 80)
        }
    }
}

/// `full_len` also accounts for any lines omitted by the caller.
fn preview(text: &str, full_len: usize, limit: usize) -> String {
    let mut short: String = text.chars().take(limit).collect();
    if short.len() < full_len {
        short.push('…');
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    fn describe(name: &str, args: serde_json::Value) -> String {
        describe_call(name, args.as_object().unwrap())
    }

    #[core::prelude::v1::test]
    fn text_previews_preserve_unicode_limits_and_omitted_lines() {
        for (text, expected) in [
            ("猫".repeat(60), "猫".repeat(60)),
            ("猫".repeat(61), format!("{}…", "猫".repeat(60))),
            ("first\nsecond".into(), "first…".into()),
            ("first\n".into(), "first…".into()),
            (String::new(), String::new()),
        ] {
            assert_eq!(
                describe(SearchFile::NAME, json!({"pattern": text})),
                expected
            );
        }
        assert_eq!(describe(SearchFile::NAME, json!({"pattern": 42})), "");
    }

    #[core::prelude::v1::test]
    fn external_tool_previews_keep_json_serialization() {
        for args in [
            json!({}),
            json!({"nested": {"text": "猫\n\""}}),
            json!({"text": "猫".repeat(100)}),
        ] {
            let json = args.to_string();
            let mut expected: String = json.chars().take(80).collect();
            if expected.len() < json.len() {
                expected.push('…');
            }
            assert_eq!(describe("external_tool", args), expected);
        }
    }

    #[core::prelude::v1::test]
    fn line_range_descriptions_keep_partial_range_rules() {
        for (args, read, delete) in [
            (json!({}), "", ""),
            (json!({"start_line": 2}), "2–", ""),
            (json!({"end_line": 4}), "", ""),
            (json!({"start_line": 2, "end_line": 4}), "2–4", "2–4"),
        ] {
            assert_eq!(describe(ReadFile::NAME, args.clone()), read);
            assert_eq!(describe(DeleteLines::NAME, args), delete);
        }
    }
}
