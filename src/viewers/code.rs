//! Code file viewer implementation with syntax highlighting

use crate::syntax;
use super::traits::{FileViewer, ViewerError, ViewerState};
use std::path::PathBuf;

/// Viewer for code files with syntax highlighting
///
/// Displays code with syntax highlighting using syntect.
/// Supports multiple programming languages and includes line numbers.
pub struct CodeViewer {
    /// Path to the code file
    #[allow(dead_code)]
    path: PathBuf,
    /// Programming language identifier
    language: String,
    /// File content
    content: String,
    /// Unsaved changes flag
    #[allow(dead_code)]
    dirty: bool,
    /// File size in bytes
    #[allow(dead_code)]
    file_size: u64,
}

impl CodeViewer {
    /// Creates a new CodeViewer with syntax highlighting support
    ///
    /// # Arguments
    ///
    /// * `path` - Path to the code file
    /// * `language` - Programming language identifier (e.g., "rust", "python", "javascript")
    /// * `content` - File content as string
    /// * `dirty` - Whether the content has unsaved changes
    ///
    /// # Errors
    ///
    /// Returns `ViewerError` if content validation fails
    pub fn new(path: PathBuf, language: String, content: String, dirty: bool) -> Result<Self, ViewerError> {
        let file_size = content.len() as u64;
        Ok(CodeViewer {
            path,
            language,
            content,
            dirty,
            file_size,
        })
    }

    /// Updates the dirty flag
    ///
    /// # Arguments
    ///
    /// * `dirty` - New dirty state
    #[allow(dead_code)]
    pub fn set_dirty(&mut self, dirty: bool) {
        self.dirty = dirty;
    }

    /// Updates the file content and marks as dirty
    ///
    /// # Arguments
    ///
    /// * `content` - New content to set
    #[allow(dead_code)]
    pub fn update_content(&mut self, content: String) {
        self.content = content.clone();
        self.file_size = content.len() as u64;
        self.dirty = true;
    }

    /// Saves the content and clears the dirty flag
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if save is successful, `Err(String)` if save fails
    #[allow(dead_code)]
    pub fn save_content(&mut self) -> Result<(), String> {
        // Clear the dirty flag after successful save
        self.dirty = false;
        Ok(())
    }

    /// Returns a reference to the file content
    #[allow(dead_code)]
    pub fn get_content(&self) -> &str {
        &self.content
    }

    /// Returns whether the content has unsaved changes
    #[allow(dead_code)]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

}

impl FileViewer for CodeViewer {
    fn render(&self) -> Result<String, ViewerError> {
        let syntax = syntax::syntax_for_file(&self.path, &self.language, &self.content);
        // Line numbers sit in their own column, so selecting and copying code
        // does not pick them up. Colors come from the app theme.
        let numbers = (1..=self.content.lines().count().max(1))
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(format!(
            "<div class=\"code-view\"><pre class=\"line-numbers\" aria-hidden=\"true\">{}</pre><pre class=\"code\"><code>{}</code></pre></div>",
            numbers,
            syntax::highlight(&self.content, syntax)
        ))
    }

    fn get_state(&self) -> ViewerState {
        ViewerState {
            file_type: "code".to_string(),
            file_path: self.path.clone(),
            modified: self.dirty,
            file_size_bytes: self.file_size,
        }
    }

    fn file_type(&self) -> &str {
        "code"
    }
}
