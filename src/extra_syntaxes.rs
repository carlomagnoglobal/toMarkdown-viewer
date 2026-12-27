//! Colors for languages that two-face does not have, made from short lists of
//! their words. They are in a set of their own: adding them to the large one
//! would delay every start by a second.

use once_cell::sync::Lazy;
use std::fmt::Write;
use syntect::parsing::{syntax_definition::SyntaxDefinition, SyntaxSet, SyntaxSetBuilder};

struct Language {
    name: &'static str,
    extensions: &'static str,
    /// Patterns for comments to the end of the line, and pairs around longer ones.
    line: &'static str,
    block: Option<(&'static str, &'static str)>,
    /// Quote characters, and what stands for a quote in a text.
    quotes: &'static str,
    escape: &'static str,
    any_case: bool,
    keywords: &'static str,
    types: &'static str,
    constants: &'static str,
    /// Another pattern, for what is special to the language.
    special: &'static str,
}

const C_LIKE: Language = Language { name: "", extensions: "", line: "//", block: Some((r"/\*", r"\*/")), quotes: "\"'", escape: r"\\.", any_case: false, keywords: "", types: "", constants: "true false null", special: "" };

const LANGUAGES: &[Language] = &[
    Language {
        name: "ABAP", extensions: "abap", line: r#"^\*|""#, block: None, quotes: "'`", escape: "''", any_case: true,
        keywords: "report program data types type ref to like constants class endclass definition implementation public protected private section methods method endmethod importing exporting changing returning raising value optional default select single from into table where and or not in order by group having inner left outer join on up rows endselect loop at endloop assigning field-symbol field-symbols read with key binary search if elseif else endif case when others endcase do times enddo while endwhile check exit continue return write append insert update modify delete clear refresh free move perform form endform using tables function endfunction call create object new try catch cleanup endtry raise exception message start-of-selection end-of-selection initialization parameters select-options begin of end include interface endinterface interfaces aliases inheriting final abstract redefinition static is initial bound assigned concatenate split condense sort describe lines commit rollback work leave set get screen",
        types: "c n d t i f p x string xstring int8 decfloat16 decfloat34 standard sorted hashed any abap_bool", constants: "abap_true abap_false space sy-subrc sy-tabix sy-datum sy-uzeit sy-uname", special: "",
    },
    Language {
        name: "AutoHotkey", extensions: "ahk ahk2 ah2", line: r"(?:^|\s);", block: Some((r"^\s*/\*", r"^\s*\*/")), quotes: "\"'", escape: r#"`.|"""#, any_case: true,
        keywords: "if else loop for in while until break continue return switch case default try catch finally throw goto global local static class extends new and or not is as contains",
        types: "MsgBox Send SendInput Run RunWait Sleep WinActivate WinWait WinExist WinActive WinClose Click MouseMove Hotkey SetTimer FileRead FileAppend FileDelete FileExist InputBox ToolTip TrayTip Gui Map Array Object ComObject RegExMatch RegExReplace StrReplace StrSplit SubStr InStr StrLen Format ExitApp Reload Persistent SetTitleMatchMode SetWorkingDir CoordMode", constants: "true false unset this A_ScriptDir A_Index A_LoopField A_Now A_Clipboard", special: r"^\s*#\w+|^[^\s:;]+::",
    },
    Language {
        name: "Apex", extensions: "apex trigger",
        keywords: "public private protected global static final abstract virtual override class interface enum extends implements new return if else for while do break continue try catch finally throw this super instanceof trigger on before after insert update delete undelete upsert merge with without inherited sharing transient testmethod webservice get set when switch select from where and or not in like order by limit offset group having",
        types: "void boolean integer long double decimal string date datetime time id blob object sobject list set map", any_case: true, special: r"@\w+", ..C_LIKE
    },
    Language {
        name: "AutoIt", extensions: "au3", line: ";", block: Some((r"^\s*#(?:cs|comments-start)\b", r"^\s*#(?:ce|comments-end)\b")), quotes: "\"'", escape: r#""""#, any_case: true,
        keywords: "if then else elseif endif for to step next in while wend do until func endfunc return exit exitloop continueloop select case endselect switch endswitch local global dim const static redim byref default and or not with endwith enum volatile",
        types: "MsgBox Run RunWait Send Sleep WinActivate WinWait WinWaitActive WinExists WinClose MouseClick MouseMove ControlClick ControlSend FileOpen FileRead FileWrite FileClose IniRead IniWrite RegRead RegWrite StringSplit StringReplace StringLen StringMid ConsoleWrite InputBox GUICreate GUISetState GUIGetMsg GUICtrlCreateButton HotKeySet UBound IsArray", constants: "true false null", special: r"\$\w+|@\w+|^\s*#\w[\w-]*",
    },
    Language {
        name: "Forth", extensions: "forth fth 4th fs4", line: r"(?:^|\s)\\\s", block: Some((r"(?:^|\s)\(\s", r"\)")), quotes: "", escape: "", any_case: true,
        keywords: "if else then begin until while repeat again do ?do loop +loop leave exit recurse case of endof endcase variable constant create does> value to immediate postpone literal allot include require",
        types: "dup drop swap over rot -rot nip tuck pick roll ?dup 2dup 2drop 2swap 2over + - * / mod /mod negate abs min max and or xor invert lshift rshift = <> < > <= >= 0= 0< 0> @ ! +! c@ c! , c, cells cell+ chars here . u. .r .s cr emit space spaces type count key execute >r r> r@ i j bye words", constants: "true false", special: r#"(?:^|(?<=\s))[:;](?=\s|$)|\b(?:[.sScC]"|abort")\s[^"]*""#,
    },
    Language {
        name: "Haxe", extensions: "hx hxsl",
        keywords: "abstract break case cast catch class continue default do dynamic else enum extends extern final for from function if implements import in inline interface macro new operator overload override package private public return static super switch this throw to try typedef untyped using var while trace",
        types: "Int Float String Bool Void Dynamic Array Map Any Null Class Enum Iterator Iterable Std Math Sys", special: r"@:?[\w.]+|^\s*#(?:if|elseif|else|end|error)\b", ..C_LIKE
    },
    Language {
        name: "M4", extensions: "m4 ac", line: r"#|\bdnl\b", block: None, quotes: "", escape: "", any_case: false,
        keywords: "define undefine defn pushdef popdef indir builtin ifdef ifelse shift include sinclude undivert divert divnum changequote changecom changeword m4wrap syscmd esyscmd sysval mkstemp maketemp errprint m4exit dumpdef traceon traceoff debugmode debugfile",
        types: "len index regexp substr translit patsubst format incr decr eval forloop foreach", constants: "", special: r"\$[0-9#*@]|\b(?:AC|AM|AS|AX|LT|PKG|m4)_\w+",
    },
    Language {
        name: "REXX", extensions: "rexx rex", line: "--", block: Some((r"/\*", r"\*/")), quotes: "\"'", escape: r#"""|''"#, any_case: true,
        keywords: "address arg by call digits do drop else end exit expose fail for forever form fuzz halt if interpret iterate leave name nop novalue numeric off on options otherwise parse procedure pull push queue return say select signal source syntax then to trace until upper value var version when while with",
        types: "abbrev abs bitand bitor center changestr compare copies countstr c2d c2x datatype date delstr delword d2c d2x format insert lastpos left length linein lineout lines max min overlay pos random reverse right sign space strip substr subword symbol time translate trunc verify word wordindex wordlength wordpos words x2c x2d", constants: "rc result sigl", special: "",
    },
    Language {
        name: "Vala", extensions: "vala vapi",
        keywords: "abstract as async base break case catch class const construct continue default delegate delete do dynamic else ensures enum errordomain extern finally for foreach get if in inline interface internal is lock namespace new out override owned private protected public ref requires return set signal sizeof static struct switch this throw throws try typeof unowned using value virtual volatile weak while yield",
        types: "void bool char uchar unichar int uint short ushort long ulong int8 int16 int32 int64 uint8 uint16 uint32 uint64 size_t ssize_t float double string var", special: r"^\s*#(?:if|elif|else|endif)\b|\[\w+(?=[\](])", ..C_LIKE
    },
    Language {
        name: "Wren", extensions: "wren", quotes: "\"",
        keywords: "as break class construct continue else for foreign if import in is return static super this var while",
        types: "System Bool Class Fiber Fn List Map Null Num Object Range Sequence String", special: r"\b__?\w+", ..C_LIKE
    },
    Language {
        name: "Rusty Object Notation", extensions: "ron", quotes: "\"", keywords: "", types: "Some", constants: "true false None inf NaN", special: r"#!?\[[^\]]*\]", ..C_LIKE
    },
    Language {
        name: "Amazon Ion", extensions: "ion", keywords: "", types: "bool int float decimal timestamp string symbol blob clob struct list sexp",
        constants: "true false null nan", special: r"\$ion_1_0|[\w$]+::|\b\d{4}-\d\d-\d\dT[\d:.+Z-]*|\{\{[^}]*\}\}", ..C_LIKE
    },
];

/// Words of the scripts in templates.
const JAVASCRIPT: &str = "const let var function return if else for of in while do switch case default break continue new delete typeof instanceof void this class extends super import export from as async await yield try catch finally throw static get set interface type enum implements";

fn quoted(pattern: &str) -> String {
    format!("'{}'", pattern.replace('\'', "''"))
}

/// Longest first, so that "do" does not hide "do-while".
fn words(list: &str) -> String {
    let mut all: Vec<_> = list.split_whitespace().collect();
    all.sort_by_key(|w| std::cmp::Reverse(w.len()));
    all.iter().map(|w| w.chars().map(|c| if c.is_alphanumeric() || c == '_' { c.to_string() } else { format!("\\{c}") }).collect::<String>()).collect::<Vec<_>>().join("|")
}

fn code_rules(l: &Language) -> String {
    let mut out = String::new();
    let case = if l.any_case { "(?i)" } else { "" };
    if let Some((from, to)) = l.block {
        let _ = writeln!(out, "    - match: {}\n      push:\n        - meta_scope: comment.block\n        - match: {}\n          pop: true", quoted(&format!("{case}{from}")), quoted(&format!("{case}{to}")));
    }
    let _ = writeln!(out, "    - match: {}\n      scope: comment.line", quoted(&format!("(?:{}).*$", l.line)));
    if !l.special.is_empty() {
        let _ = writeln!(out, "    - match: {}\n      scope: entity.name.tag", quoted(&format!("{case}(?:{})", l.special)));
    }
    for q in l.quotes.chars() {
        // Doubled quotes only count in the texts that have them around.
        let escape = l.escape.split('|').filter(|e| e.starts_with(['\\', '`']) || e.starts_with(q)).collect::<Vec<_>>().join("|");
        let escape = if escape.is_empty() { "(?!)".to_string() } else { escape };
        let _ = writeln!(out, "    - match: {}\n      push:\n        - meta_scope: string.quoted\n        - match: {}\n          scope: constant.character.escape\n        - match: {}\n          pop: true", quoted(&q.to_string()), quoted(&escape), quoted(&format!("{q}|$")));
    }
    // Words may have signs in them, as in "field-symbols" and "2dup".
    let (before, after) = (r"(?<![\w.$-])", r"(?![\w-])");
    let (before, after) = if l.name == "Forth" { (r"(?<!\S)", r"(?!\S)") } else { (before, after) };
    for (list, scope) in [(l.keywords, "keyword.control"), (l.types, "support.type"), (l.constants, "constant.language")] {
        if !list.is_empty() {
            let _ = writeln!(out, "    - match: {}\n      scope: {scope}", quoted(&format!("{case}{before}(?:{}){after}", words(list))));
        }
    }
    let _ = writeln!(out, "    - match: {}\n      scope: constant.numeric", quoted(&format!(r"{before}(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d+)?(?:[eE][+-]?\d+)?){after}")));
    let _ = writeln!(out, "    - match: {}\n      scope: entity.name.function", quoted(r"\b[A-Za-z_]\w*(?=\s*\()"));
    out
}

/// HTML with parts in another language: (start, end, words, comment inside).
fn template(name: &str, extensions: &str, comments: &[(&str, &str)], parts: &[(&str, &str, &'static str)], front: bool) -> String {
    let mut out = format!("%YAML 1.2\n---\nname: {name}\nfile_extensions: [{extensions}]\nscope: text.html.{}\ncontexts:\n  main:\n", extensions.split(',').next().unwrap());
    if front {
        let _ = writeln!(out, "    - match: '^---\\s*$'\n      scope: comment.line\n      push:\n        - match: '^---\\s*$'\n          scope: comment.line\n          pop: true\n        - include: script");
    }
    out += "    - include: html\n  html:\n";
    let mut inserts = String::new();
    for (from, to) in comments {
        let _ = writeln!(inserts, "    - match: {}\n      push:\n        - meta_scope: comment.block\n        - match: {}\n          pop: true", quoted(from), quoted(to));
    }
    for (i, (from, to, _)) in parts.iter().enumerate() {
        let _ = writeln!(inserts, "    - match: {}\n      scope: keyword.operator\n      push:\n        - match: {}\n          scope: keyword.operator\n          pop: true\n        - include: part{i}", quoted(from), quoted(to));
    }
    out += "    - include: inserts\n    - match: '<!--'\n      push:\n        - meta_scope: comment.block\n        - match: '-->'\n          pop: true\n    - match: '(<)(script|style)\\b'\n      captures:\n        2: entity.name.tag\n      push:\n        - match: '(</)(script|style)(>)'\n          captures:\n            2: entity.name.tag\n          pop: true\n        - include: script\n    - match: '(</?)([\\w:.-]+)'\n      captures:\n        2: entity.name.tag\n      push:\n        - match: '/?>'\n          pop: true\n        - include: inserts\n        - match: '[\\w:@.#-]+(?=\\s*=)'\n          scope: entity.other.attribute-name\n        - match: '\"'\n          push:\n            - meta_scope: string.quoted\n            - match: '\"'\n              pop: true\n            - include: inserts\n        - match: \"'\"\n          push:\n            - meta_scope: string.quoted\n            - match: \"'\"\n              pop: true\n            - include: inserts\n    - match: '&[#\\w]+;'\n      scope: constant.character.entity\n";
    let _ = writeln!(out, "  inserts:\n{inserts}  script:\n{}", code_rules(&Language { keywords: JAVASCRIPT, constants: "true false null undefined", quotes: "\"'`", ..C_LIKE }));
    for (i, (_, _, keywords)) in parts.iter().enumerate() {
        // Braces inside must not end the part.
        let nested = if front { "    - match: '\\{'\n      push:\n        - match: '\\}'\n          pop: true\n        - include: html\n        - include: script\n    - include: html\n" } else { "" };
        let _ = writeln!(out, "  part{i}:\n{nested}{}", code_rules(&Language { line: if keywords.is_empty() { "//" } else { "(?!)" }, block: if keywords.is_empty() { C_LIKE.block } else { None }, keywords: if keywords.is_empty() { JAVASCRIPT } else { keywords }, constants: "true false null nil undefined empty blank this", quotes: "\"'", ..C_LIKE }));
    }
    out
}

fn pug() -> String {
    let script = code_rules(&Language { keywords: JAVASCRIPT, constants: "true false null undefined", quotes: "\"'`", ..C_LIKE });
    format!(
        r##"%YAML 1.2
---
name: Pug
file_extensions: [pug, jade]
scope: text.html.pug
contexts:
  main:
    - match: '^\s*//-?.*$'
      scope: comment.line
    - match: '^\s*(doctype)\b(.*)$'
      captures:
        1: keyword.control
        2: constant.language
    - match: '^\s*(?:extends|include|block|append|prepend|mixin|if|else if|else|unless|each|for|while|case|when|default)\b|^\s*\+[\w-]+'
      scope: keyword.control
      push: code
    - match: '^\s*(?=-|!?=)'
      push: code
    - match: '^\s*(?=[\w.#])'
      push: tag
    - match: '^\s*\|'
      scope: keyword.operator
    - include: inserts
  tag:
    - match: '[.][\w-]+|#[\w-]+'
      scope: entity.other.attribute-name
    - match: '[A-Za-z][\w:-]*'
      scope: entity.name.tag
    - match: '\('
      set: attributes
    - match: '(?=!?=)'
      set: code
    - match: '(?=\s)|$|.'
      pop: true
  attributes:
    - match: '\)(?=!?=)'
      set: code
    - match: '\)'
      pop: true
    - match: '[\w:@.-]+(?=\s*!?=)'
      scope: entity.other.attribute-name
    - include: script
  code:
    - match: '$'
      pop: true
    - include: script
  inserts:
    - match: '[#!]\{{'
      scope: keyword.operator
      push:
        - match: '\}}'
          scope: keyword.operator
          pop: true
        - include: script
  script:
{script}"##
    )
}

fn definitions() -> Vec<String> {
    let mut out: Vec<String> = LANGUAGES
        .iter()
        .map(|l| format!("%YAML 1.2\n---\nname: {}\nfile_extensions: [{}]\nscope: source.{}\ncontexts:\n  main:\n{}", l.name, l.extensions.replace(' ', ", "), l.extensions.split(' ').next().unwrap(), code_rules(l)))
        .collect();
    const LIQUID: &str = "if elsif else endif unless endunless case when endcase for endfor in break continue cycle tablerow endtablerow assign capture endcapture increment decrement include render section layout raw endraw paginate endpaginate form endform schema endschema style endstyle javascript endjavascript stylesheet endstylesheet and or contains with as by limit offset reversed";
    const BARS: &str = "#if /if #each /each #unless /unless #with /with else if as lookup log";
    out.push(template("Astro", "astro", &[], &[(r"\{", r"\}", "")], true));
    out.push(template("Embedded JavaScript", "ejs", &[("<%#", "%>")], &[("<%[=_-]?", "[_-]?%>", "")], false));
    out.push(template("Handlebars", "hbs, handlebars", &[(r"\{\{~?!--", r"--~?\}\}"), (r"\{\{~?!", r"\}\}")], &[(r"\{\{\{?~?", r"~?\}?\}\}", BARS)], false));
    out.push(template("Mustache", "mustache", &[(r"\{\{!", r"\}\}")], &[(r"\{\{\{?[#^/&>=]?", r"=?\}?\}\}", "if")], false));
    out.push(template("Liquid", "liquid", &[(r"\{%-?\s*comment\s*-?%\}", r"\{%-?\s*endcomment\s*-?%\}"), (r"\{%-?\s*#", r"-?%\}")], &[(r"\{\{-?", r"-?\}\}", LIQUID), (r"\{%-?", r"-?%\}", LIQUID)], false));
    out.push(pug());
    out
}

pub static EXTRA: Lazy<SyntaxSet> = Lazy::new(|| {
    let mut set = SyntaxSetBuilder::new();
    for text in definitions() {
        match SyntaxDefinition::load_from_str(&text, true, None) {
            Ok(syntax) => set.add(syntax),
            Err(e) => eprintln!("A syntax cannot be used: {e}"),
        }
    }
    set.build()
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_definitions_load() {
        for text in definitions() {
            SyntaxDefinition::load_from_str(&text, true, None).unwrap_or_else(|e| panic!("{e}\n{text}"));
        }
        assert_eq!(EXTRA.syntaxes().len(), LANGUAGES.len() + 6);
    }

    /// The text with a class around it.
    fn has(ext: &str, code: &str, class: &str, text: &str) -> bool {
        let html = crate::syntax::highlight(code, crate::syntax::syntax_for_token(ext).unwrap());
        let plain: String = html.split('<').enumerate().map(|(i, p)| if i == 0 { p } else { p.split_once('>').unwrap().1 }).collect();
        assert_eq!(plain.replace("&#39;", "'"), crate::syntax::escape_html(code), "{ext}"); // nothing lost
        html.contains(&format!("<span class=\"{class}\">{}", crate::syntax::escape_html(text)))
    }

    #[test]
    fn languages_have_their_colors() {
        for (ext, code, class, text) in [
            ("abap", "REPORT z.\n* all\nWRITE 'a''b'.\n", "comment line", "* all"),
            ("ahk", "MsgBox \"a\" ; note\n", "support type", "MsgBox"),
            ("apex", "Public static void a() {}\n", "keyword control", "Public"),
            ("au3", "$x = 1 ; note\n", "entity name tag", "$x"),
            ("forth", ": SQ DUP * ;\n", "support type", "DUP"),
            ("hx", "class A { /* b */ }\n", "keyword control", "class"),
            ("m4", "define(`A', 1)dnl x\n", "comment line", "dnl x"),
            ("rexx", "say 'x'\n", "keyword control", "say"),
            ("vala", "string s = null;\n", "constant language", "null"),
            ("wren", "class A {}\n", "keyword control", "class"),
            ("ron", "(a: Some(1))\n", "support type", "Some"),
            ("ion", "{a: null}\n", "constant language", "null"),
            ("astro", "---\nconst a = 1;\n---\n<p>{a ? <b>x</b> : null}</p>\n", "keyword control", "const"),
            ("ejs", "<h1><%= new Date() %></h1>\n", "keyword control", "new"),
            ("hbs", "<p>{{#each a}}{{!-- no --}}{{/each}}</p>\n", "keyword control", "#each"),
            ("mustache", "<p>{{! no }}{{a}}</p>\n", "comment block", "{{! no }}"),
            ("liquid", "{% if a %}<b>{{ a }}</b>{% endif %}\n", "keyword control", "endif"),
            ("pug", "html\n  a.big(href='x')= title\n  // note\n", "entity name tag", "html"),
        ] {
            assert!(has(ext, code, class, text), "{ext}: {}", crate::syntax::highlight(code, crate::syntax::syntax_for_token(ext).unwrap()));
        }
    }

    #[test]
    fn one_long_line_does_not_take_all_colors() {
        let code = format!("let a = 1;\nlet b = \"{}<\";\nlet c = 2;\n", "x".repeat(6000));
        assert!(has("ts", &code, "storage type js", "let") || crate::syntax::highlight(&code, crate::syntax::syntax_for_token("ts").unwrap()).matches("constant numeric").count() == 2);
    }
}
