//! Jupyter notebooks as Markdown: text, code and what the code printed.
//! Nothing is run, and web pages in results are left out.

use serde_json::Value;

/// Texts are one piece, or a list of lines.
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(lines) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

/// A fence longer than any in the text.
fn fenced(language: &str, body: &str) -> String {
    let longest = body.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{}\n{fence}\n\n", body.trim_end_matches('\n'))
}

/// Without the codes for colors of a terminal.
fn uncolored(text: &str) -> String {
    let mut out = String::new();
    let mut parts = text.split("\x1b[");
    out += parts.next().unwrap_or_default();
    for part in parts {
        let end = part.find(|c: char| c.is_ascii_alphabetic()).map_or(part.len(), |i| i + 1);
        out += &part[end..];
    }
    out
}

fn picture(data: &Value) -> Option<String> {
    ["image/png", "image/jpeg", "image/gif", "image/webp"].iter().find_map(|kind| {
        let code: String = text(data.get(*kind)?).split_whitespace().collect();
        (!code.is_empty() && code.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))).then(|| format!("data:{kind};base64,{code}"))
    })
}

/// None if this is not a notebook.
pub fn to_markdown(source: &str) -> Option<String> {
    let book: Value = serde_json::from_str(source).ok()?;
    // Before version 4, the cells were in sheets.
    let cells = book.get("cells").or_else(|| book.get("worksheets")?.get(0)?.get("cells"))?.as_array()?;
    let about = book.get("metadata");
    let language = about
        .and_then(|m| m.pointer("/language_info/name").or(m.pointer("/kernelspec/language")))
        .and_then(Value::as_str)
        .filter(|l| l.chars().all(|c| c.is_alphanumeric() || "+#-_".contains(c)))
        .unwrap_or("python")
        .to_lowercase();
    let mut out = String::new();
    for cell in cells {
        let source = text(cell.get("source").or(cell.get("input")).unwrap_or(&Value::Null));
        match cell.get("cell_type").and_then(Value::as_str) {
            Some("markdown") => {
                let mut source = source;
                // Pictures kept in the cell.
                for (name, data) in cell.get("attachments").and_then(Value::as_object).into_iter().flatten() {
                    if let Some(url) = picture(data) {
                        source = source.replace(&format!("attachment:{name}"), &url);
                    }
                }
                out += &format!("{source}\n\n");
            }
            Some("heading") => out += &format!("{} {source}\n\n", "#".repeat(cell.get("level").and_then(Value::as_u64).unwrap_or(1).clamp(1, 6) as usize)),
            Some("code") => {
                let number = cell.get("execution_count").or(cell.get("prompt_number")).and_then(Value::as_u64).map_or(" ".to_string(), |n| n.to_string());
                out += &format!("<small>In [{number}]</small>\n\n{}", fenced(&language, &source));
                let results = cell.get("outputs").and_then(Value::as_array).into_iter().flatten();
                let mut shown = String::new();
                for result in results {
                    let data = result.get("data").unwrap_or(result);
                    if let Some(url) = picture(data) {
                        shown += &format!("![Result]({url})\n\n");
                        continue;
                    }
                    if let Some(latex) = data.get("text/latex").or(data.get("text/markdown")) {
                        shown += &format!("{}\n\n", text(latex));
                        continue;
                    }
                    let mut plain = text(data.get("text/plain").or(result.get("text")).unwrap_or(&Value::Null));
                    if plain.is_empty() {
                        plain = text(result.get("traceback").unwrap_or(&Value::Null));
                        if let Some(Value::Array(lines)) = result.get("traceback") {
                            plain = lines.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
                        }
                    }
                    if plain.is_empty() && result.get("ename").is_some() {
                        plain = format!("{}: {}", text(&result["ename"]), text(&result["evalue"]));
                    }
                    if !plain.is_empty() {
                        shown += &fenced("text", &uncolored(&plain));
                    } else if data.is_object() && !data.as_object().is_some_and(|d| d.is_empty()) {
                        shown += "*(A result that cannot be shown here)*\n\n";
                    }
                }
                if !shown.is_empty() {
                    out += &format!("<small>Out [{number}]</small>\n\n{shown}");
                }
            }
            _ => out += &fenced("text", &source),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn cells_become_markdown() {
        let md = super::to_markdown(r##"{"metadata":{"kernelspec":{"language":"R"}},"cells":[{"cell_type":"markdown","source":["# T\n","x"]},
            {"cell_type":"code","execution_count":3,"source":"a <- '```'","outputs":[{"output_type":"stream","text":["\u001b[31mred\u001b[0m\n"]},{"data":{"image/png":"aGk=\n","text/plain":"<Fig>"}},{"data":{"text/html":"<script>x</script>"}}]}]}"##).unwrap();
        assert!(md.starts_with("# T\nx\n\n<small>In [3]</small>\n\n````r\na <- '```'\n````"), "{md}");
        assert!(md.contains("```text\nred\n```") && md.contains("(data:image/png;base64,aGk=)") && !md.contains("script"), "{md}");
        assert!(super::to_markdown("{\"a\":1}").is_none());
    }
}
