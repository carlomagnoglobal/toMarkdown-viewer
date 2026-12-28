use std::path::Path;

/// File type classification for viewer routing
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileType {
    /// Markdown files (.md, .markdown)
    Markdown,
    /// Code files with detected language
    Code { language: String },
    /// Image files with format name
    Image { format: String },
    /// Unknown/binary files (fallback)
    Hex,
}

/// Language mappings from file extension to language name
const LANGUAGE_MAP: &[(&str, &str)] = &[
    // Web
    ("js", "javascript"),
    ("ts", "typescript"),
    ("jsx", "jsx"),
    ("tsx", "tsx"),
    ("html", "html"),
    ("htm", "html"),
    ("css", "css"),
    ("scss", "scss"),
    ("sass", "scss"),
    ("less", "less"),
    ("vue", "vue"),
    ("svelte", "svelte"),
    // Python
    ("py", "python"),
    ("pyx", "python"),
    ("pyi", "python"),
    ("ipynb", "python"),
    ("pyc", "python"),
    // Rust
    ("rs", "rust"),
    // Go
    ("go", "go"),
    ("mod", "go"),
    // C/C++
    ("c", "c"),
    ("cpp", "cpp"),
    ("cc", "cpp"),
    ("cxx", "cpp"),
    ("h", "c"),
    ("hpp", "cpp"),
    ("h++", "cpp"),
    // Java/JVM
    ("java", "java"),
    ("kt", "kotlin"),
    ("kts", "kotlin"),
    ("scala", "scala"),
    ("gradle", "groovy"),
    ("groovy", "groovy"),
    // C#/.NET
    ("cs", "csharp"),
    ("csx", "csharp"),
    ("fsx", "fsharp"),
    ("fs", "fsharp"),
    ("vb", "vbnet"),
    ("vbs", "vbnet"),
    // PHP
    ("php", "php"),
    ("phtml", "php"),
    ("php5", "php"),
    ("php7", "php"),
    ("php8", "php"),
    // Ruby
    ("rb", "ruby"),
    ("erb", "ruby"),
    ("rbx", "ruby"),
    ("gemfile", "ruby"),
    // Shell
    ("sh", "bash"),
    ("bash", "bash"),
    ("zsh", "bash"),
    ("fish", "fish"),
    ("ps1", "powershell"),
    // Lisp/Scheme
    ("el", "elisp"),
    ("lisp", "lisp"),
    ("cl", "lisp"),
    ("clj", "clojure"),
    ("cljs", "clojure"),
    // Config/Data/Markup
    ("json", "json"),
    ("jsonc", "json"),
    ("json5", "json"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("toml", "toml"),
    ("xml", "xml"),
    ("dclg", "xml"),
    ("dclx", "xml"),
    ("tex", "latex"),
    ("sty", "latex"),
    ("cls", "latex"),
    ("ltx", "latex"),
    ("dtx", "latex"),
    ("bib", "bibtex"),
    ("ini", "ini"),
    ("cfg", "ini"),
    ("conf", "bash"),
    ("env", "bash"),
    ("properties", "properties"),
    ("sql", "sql"),
    ("sqlite", "sql"),
    ("tsql", "sql"),
    ("plsql", "sql"),
    ("psql", "sql"),
    // Oracle PL/SQL object exports (Toad for Oracle, PL/SQL Developer, SQL Developer)
    ("pkb", "sql"),
    ("pks", "sql"),
    ("pkh", "sql"),
    ("pck", "sql"),
    ("spc", "sql"),
    ("bdy", "sql"),
    ("typ", "sql"),
    ("tps", "sql"),
    ("tpb", "sql"),
    ("trg", "sql"),
    ("prc", "sql"),
    ("fnc", "sql"),
    ("vw", "sql"),
    ("tab", "sql"),
    // Markup/Templates
    ("markdown", "markdown"),
    ("tex", "latex"),
    ("latex", "latex"),
    ("rst", "rst"),
    ("wiki", "mediawiki"),
    ("wikitext", "mediawiki"),
    ("mediawiki", "mediawiki"),
    ("mw", "mediawiki"),
    ("asciidoc", "asciidoc"),
    ("adoc", "asciidoc"),
    ("handlebars", "handlebars"),
    ("hbs", "handlebars"),
    // Build/CI
    ("dockerfile", "dockerfile"),
    ("dockerfile.prod", "dockerfile"),
    ("makefile", "makefile"),
    ("cmake", "cmake"),
    // Java build
    ("pom", "xml"),
    // Go modules
    ("sum", "bash"),
    // Perl
    ("pl", "perl"),
    ("pm", "perl"),
    // R/Statistics
    ("r", "r"),
    ("R", "r"),
    ("rmd", "markdown"),
    // Lua
    ("lua", "lua"),
    // Swift/iOS
    ("swift", "swift"),
    ("m", "objective-c"),
    ("mm", "objective-c++"),
    // Dart
    ("dart", "dart"),
    // Kotlin mobile
    ("gradle.kts", "kotlin"),
    // Text
    ("txt", "plaintext"),
];

/// Image format mappings from file extension to format name
const IMAGE_EXTENSIONS: &[(&str, &str)] = &[
    ("png", "png"),
    ("jpg", "jpeg"),
    ("jpeg", "jpeg"),
    ("gif", "gif"),
    ("svg", "svg"),
    ("webp", "webp"),
    ("avif", "avif"),
    ("tiff", "tiff"),
    ("tif", "tiff"),
    ("bmp", "bmp"),
    ("ico", "ico"),
    ("jxl", "jxl"),
    ("psd", "psd"),
    ("psb", "psb"),
    ("heic", "heic"),
    ("heif", "heif"),
];

/// Detect file type based on file extension
///
/// Detection order:
/// 1. Markdown (.md or .markdown) → Markdown
/// 2. Code files → Code { language }
/// 3. Image files → Image { format }
/// 4. Default → Hex
pub fn detect_file_type(path: &Path) -> FileType {
    // Get filename and convert to lowercase
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_lowercase();

    // Check for Dockerfile (special case: no extension)
    if filename == "dockerfile" || filename.ends_with(".dockerfile") {
        return FileType::Code {
            language: "dockerfile".to_string(),
        };
    }

    // Get file extension and convert to lowercase
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // Check if markdown
    if extension == "md" || extension == "markdown" {
        return FileType::Markdown;
    }

    // Check code extensions
    for (ext, language) in LANGUAGE_MAP {
        if extension == *ext {
            return FileType::Code {
                language: language.to_string(),
            };
        }
    }

    // Check image extensions
    for (ext, format) in IMAGE_EXTENSIONS {
        if extension == *ext {
            return FileType::Image {
                format: format.to_string(),
            };
        }
    }

    // Default to hex for unknown types
    FileType::Hex
}

/// Lowercase extension without the dot, or "".
pub fn extension_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Detect the type of an existing file, checking its content where the
/// extension is unknown (Jenkinsfile, .service, LICENSE) or misleading (.pyc,
/// .sqlite): text opens as code, everything else as hex.
pub fn detect_file_type_with_content(path: &Path) -> std::io::Result<FileType> {
    use std::io::Read;

    let by_name = detect_file_type(path);
    if matches!(by_name, FileType::Markdown | FileType::Image { .. }) {
        return Ok(by_name);
    }
    let mut head = Vec::new();
    std::fs::File::open(path)?.take(8192).read_to_end(&mut head)?;
    Ok(match by_name {
        _ if !looks_like_text(&head) => FileType::Hex,
        FileType::Hex => FileType::Code { language: "plaintext".to_string() },
        code => code,
    })
}

/// The text of a file, and whether it is UTF-8, so that it can be saved again.
pub fn decode_text(bytes: Vec<u8>) -> (String, bool) {
    if let Some(encoding) = utf16(&bytes) {
        return (encoding.decode(&bytes).0.into_owned(), false);
    }
    match String::from_utf8(bytes) {
        Ok(text) => (text, true),
        Err(e) => (encoding_rs::WINDOWS_1252.decode_without_bom_handling(e.as_bytes()).0.into_owned(), false),
    }
}

/// Which UTF-16 a text is in, by the mark at its start.
fn utf16(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    encoding_rs::Encoding::for_bom(bytes).map(|(e, _)| e).filter(|e| *e != encoding_rs::UTF_8)
}

/// Text has no control characters besides whitespace, form feed and escape.
/// If it is not UTF-8, only some bytes may be non-ASCII (e.g. Latin-1).
pub fn looks_like_text(head: &[u8]) -> bool {
    if let Some(encoding) = utf16(head) {
        let text = encoding.decode(&head[..head.len() & !1]).0;
        let odd = text.chars().filter(|c| *c == '\u{fffd}' || c.is_control() && !c.is_whitespace()).count();
        return text.chars().count() > 0 && odd * 100 <= text.chars().count();
    }
    let control = |b: &u8| (*b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B)) || *b == 0x7F;
    if head.iter().any(control) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // Cut in the middle of a character at the end of the sample.
        Err(e) if e.error_len().is_none() => true,
        Err(_) => head.iter().filter(|b| !b.is_ascii()).count() * 10 < head.len() * 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_is_text() {
        let bytes: Vec<u8> = "\u{feff}<a>ñ 山</a>\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(looks_like_text(&bytes));
        assert_eq!(decode_text(bytes), ("<a>ñ 山</a>\n".to_string(), false));
        assert!(!looks_like_text(b"\xff\xfe\x01\x00\x02\x00\x03\x00"));
        assert_eq!(decode_text(b"\x80 5".to_vec()).0, "€ 5");
    }

    #[test]
    fn test_markdown_extensions() {
        assert_eq!(detect_file_type(Path::new("file.md")), FileType::Markdown);
        assert_eq!(
            detect_file_type(Path::new("file.markdown")),
            FileType::Markdown
        );
    }

    #[test]
    fn test_case_insensitive() {
        assert_eq!(detect_file_type(Path::new("file.MD")), FileType::Markdown);
        assert_eq!(
            detect_file_type(Path::new("file.Markdown")),
            FileType::Markdown
        );
        match detect_file_type(Path::new("file.PY")) {
            FileType::Code { language } => assert_eq!(language, "python"),
            _ => panic!("Expected python code"),
        }
    }

    #[test]
    fn test_various_code_extensions() {
        match detect_file_type(Path::new("file.rs")) {
            FileType::Code { language } => assert_eq!(language, "rust"),
            _ => panic!("Expected rust code"),
        }

        match detect_file_type(Path::new("file.py")) {
            FileType::Code { language } => assert_eq!(language, "python"),
            _ => panic!("Expected python code"),
        }

        match detect_file_type(Path::new("file.ts")) {
            FileType::Code { language } => assert_eq!(language, "typescript"),
            _ => panic!("Expected typescript code"),
        }

        match detect_file_type(Path::new("file.go")) {
            FileType::Code { language } => assert_eq!(language, "go"),
            _ => panic!("Expected go code"),
        }
    }

    #[test]
    fn test_various_image_extensions() {
        match detect_file_type(Path::new("image.png")) {
            FileType::Image { format } => assert_eq!(format, "png"),
            _ => panic!("Expected png image"),
        }

        match detect_file_type(Path::new("image.jpg")) {
            FileType::Image { format } => assert_eq!(format, "jpeg"),
            _ => panic!("Expected jpeg image"),
        }

        match detect_file_type(Path::new("image.gif")) {
            FileType::Image { format } => assert_eq!(format, "gif"),
            _ => panic!("Expected gif image"),
        }

        match detect_file_type(Path::new("image.webp")) {
            FileType::Image { format } => assert_eq!(format, "webp"),
            _ => panic!("Expected webp image"),
        }
    }

    #[test]
    fn test_database_ide_sql_extensions() {
        for ext in [
            "pkb", "pks", "pkh", "pck", "spc", "bdy", "typ", "tps", "tpb", "trg", "prc", "fnc",
            "vw", "tab", "psql",
        ] {
            let path_str = format!("file.{ext}");
            match detect_file_type(Path::new(&path_str)) {
                FileType::Code { language } => assert_eq!(language, "sql", "for extension {ext}"),
                _ => panic!("Expected sql code for extension {ext}"),
            }
        }
    }

    #[test]
    fn test_hex_fallback() {
        assert_eq!(detect_file_type(Path::new("file.bin")), FileType::Hex);
        assert_eq!(detect_file_type(Path::new("file.xyz")), FileType::Hex);
        assert_eq!(detect_file_type(Path::new("file.unknown")), FileType::Hex);
        assert_eq!(detect_file_type(Path::new("file")), FileType::Hex); // No extension
    }

    #[test]
    fn test_language_mapping_coverage() {
        // Test a sample from each language category
        match detect_file_type(Path::new("file.js")) {
            FileType::Code { language } => assert_eq!(language, "javascript"),
            _ => panic!("Expected javascript"),
        }

        match detect_file_type(Path::new("file.php")) {
            FileType::Code { language } => assert_eq!(language, "php"),
            _ => panic!("Expected php"),
        }

        match detect_file_type(Path::new("file.rb")) {
            FileType::Code { language } => assert_eq!(language, "ruby"),
            _ => panic!("Expected ruby"),
        }

        match detect_file_type(Path::new("file.json")) {
            FileType::Code { language } => assert_eq!(language, "json"),
            _ => panic!("Expected json"),
        }
    }
}
