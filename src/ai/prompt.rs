//! What the model is told: the system prompt for each mode and the user's message with the
//! context of the file. Model-facing text, so it is not part of the interface translations.

use super::config::AgentMode;
use super::working_copy::line_count;

/// A file this small goes into the request as is, saving a read.
const INLINE_FILE_BYTES: usize = 16 * 1024;

/// What the agent knows about its file besides the text.
#[derive(Clone)]
pub struct FileInfo {
    pub name: String,
    pub language: String,
    /// One-based line and column of the caret.
    pub caret: (u32, u32),
    /// The selected text, when there is a selection.
    pub selection: Option<String>,
}

pub fn preamble(mode: AgentMode, file: &FileInfo, mcp_tools: bool) -> String {
    let mut text = format!(
        "You are the assistant of FlexyPad, a text editor. You work with exactly one file: \
         \"{name}\" (language: {language}). Use the file tools to read it; do not assume its \
         content. Answer in the language the user writes in. Be concise; use Markdown.\n",
        name = file.name,
        language = file.language,
    );
    match mode {
        AgentMode::Ask => text.push_str(
            "Mode: Ask. You can read and search the file but cannot change it. When the user \
             wants a change, explain it or show the new text in a code block, and mention that \
             Agent mode can apply it.\n",
        ),
        AgentMode::Agent => text.push_str(
            "Mode: Agent. Make the requested changes with the editing tools. They change a \
             working copy: the user reviews a diff and decides whether to apply it to the \
             editor without saving the file to disk, so do not \
             ask for confirmation before editing. Read the part you change first, prefer \
             small exact replacements with replace_text, keep the file's style and \
             indentation, and change nothing beyond the request. When done, summarize what \
             you changed in a few lines.\n",
        ),
    }
    if mcp_tools {
        text.push_str(
            "Tools from MCP servers are also available; use them only when the request needs \
             them.\n",
        );
    }
    text
}

/// The user's request with the current state of the file.
pub fn user_message(prompt: &str, file: &FileInfo, text: &str) -> String {
    let mut message = String::new();
    let lines = line_count(text);
    message.push_str(&format!(
        "<file name=\"{}\" lines=\"{lines}\" caret=\"{}:{}\">\n",
        file.name, file.caret.0, file.caret.1
    ));
    if text.len() <= INLINE_FILE_BYTES {
        message.push_str("Current content (line numbers are not part of the text):\n");
        for (number, line) in text.lines().enumerate() {
            message.push_str(&format!("{:>6}| {line}\n", number + 1));
        }
    } else {
        message.push_str("The file is large; read the parts you need with read_file.\n");
    }
    message.push_str("</file>\n");
    if let Some(selection) = &file.selection {
        message.push_str(&format!("<selection>\n{selection}\n</selection>\n"));
    }
    message.push('\n');
    message.push_str(prompt);
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> FileInfo {
        FileInfo {
            name: "a.rs".into(),
            language: "Rust".into(),
            caret: (2, 1),
            selection: Some("two".into()),
        }
    }

    #[core::prelude::v1::test]
    fn small_files_are_inlined_with_line_numbers() {
        let message = user_message("Fix it", &info(), "one\ntwo\n");
        assert!(message.contains("     2| two\n"));
        assert!(message.contains("<selection>\ntwo\n</selection>"));
        assert!(message.ends_with("Fix it"));
    }

    #[core::prelude::v1::test]
    fn large_files_are_read_with_the_tool() {
        let text = "x\n".repeat(INLINE_FILE_BYTES);
        let message = user_message("Fix it", &info(), &text);
        assert!(message.contains("read_file"));
        assert!(!message.contains("     1| x"));
    }

    #[core::prelude::v1::test]
    fn modes_have_different_rules() {
        let ask = preamble(AgentMode::Ask, &info(), false);
        let agent = preamble(AgentMode::Agent, &info(), true);
        assert!(ask.contains("cannot change"));
        assert!(agent.contains("working copy") && agent.contains("MCP"));
    }
}
