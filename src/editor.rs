//! Editing text in the user's own editor ($VISUAL / $EDITOR), outside the TUI.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::app::EditOutcome;

/// The editor to run: `$VISUAL`, then `$EDITOR`, then `vi`. May include arguments ("code --wait").
pub fn editor_command() -> String {
    ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|e| !e.trim().is_empty())
        .unwrap_or_else(|| if cfg!(windows) { "notepad".into() } else { "vi".into() })
}

/// Writes `text` to a temporary Markdown file named after `title`, runs `editor` on it,
/// waits for it to exit and reads the file back. The file is deleted afterwards.
pub fn edit_text(editor: &str, title: &str, text: &str) -> Result<EditOutcome> {
    let program = editor.split_whitespace().next().context("the editor command is empty (set $EDITOR)")?;

    let initial = if text.trim().is_empty() { String::new() } else { format!("{}\n", text.trim_end()) };
    let mut file = tempfile::Builder::new().prefix(&format!("chores-{}-", slug(title))).suffix(".md").tempfile()?;
    file.write_all(initial.as_bytes())?;
    file.flush()?;

    let status = editor_process(editor, file.path())
        .status()
        .with_context(|| format!("could not start the editor {program:?}; set $EDITOR"))?;
    if cfg!(unix) && status.code() == Some(127) {
        bail!("could not start the editor {program:?} (command not found); set $EDITOR");
    }
    if !status.success() {
        return Ok(EditOutcome::Failed(format!("The editor ({program}) exited with {status}")));
    }
    // Read by path: many editors save by replacing the file.
    let edited = std::fs::read_to_string(file.path()).context("could not read the edited file")?;
    Ok(if edited == initial { EditOutcome::Unchanged } else { EditOutcome::Changed(edited) })
}

/// The editor command with `path` appended. On Unix it goes through `sh` (like git does), so
/// `$EDITOR` may contain arguments and quoting, e.g. `code --wait` or `emacs -nw`.
fn editor_process(editor: &str, path: &Path) -> Command {
    if cfg!(unix) {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(format!("{editor} \"$@\"")).arg("sh").arg(path);
        cmd
    } else {
        let mut words = editor.split_whitespace();
        let mut cmd = Command::new(words.next().unwrap_or("notepad"));
        cmd.args(words).arg(path);
        cmd
    }
}

/// `Pinaattiletut äö!` → `pinaattiletut-äö`, for readable temporary file names.
fn slug(title: &str) -> String {
    let s: String = title.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let s: Vec<&str> = s.split('-').filter(|p| !p.is_empty()).collect();
    s.join("-").chars().take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_through_the_editor_command() {
        let out = edit_text("sed -i s/Paista/Keitä/", "Letut", "Paista pannulla.").unwrap();
        assert_eq!(out, EditOutcome::Changed("Keitä pannulla.\n".into()));
        assert_eq!(edit_text("true", "Letut", "Paista.").unwrap(), EditOutcome::Unchanged);
        let EditOutcome::Failed(msg) = edit_text("false", "Letut", "x").unwrap() else { panic!() };
        assert!(msg.contains("false"), "{msg}");
        assert!(edit_text("no-such-editor-xyz", "Letut", "x").is_err());
    }

    #[test]
    fn file_gets_the_text_and_a_readable_name() {
        // The "editor" appends the file's own name, so both are visible in the result.
        let out = edit_text("sh -c 'basename \"$0\" >> \"$0\"'", "Pinaattiletut äö!", "Ohje").unwrap();
        let EditOutcome::Changed(text) = out else { panic!() };
        assert!(text.starts_with("Ohje\nchores-pinaattiletut-äö-"), "{text}");
        assert!(text.trim_end().ends_with(".md"), "{text}");
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Pinaattiletut äö!"), "pinaattiletut-äö");
        assert_eq!(slug("  --  "), "");
    }
}
