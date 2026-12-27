//! LaTeX as a page, without TeX: text, structure, tables, references and
//! formulas (which the page draws with KaTeX). It is for reading and writing;
//! the exact layout is that of the PDF (see `books::latex_to_pdf`).
//!
//! The document is read twice, as TeX does, so that references to what comes
//! later are known. Everything from the file is escaped.

use crate::bibtex::{self, Entry};
use crate::render::highlight_code;
use crate::wikitext::encode;
use std::collections::{BTreeSet, HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

const MAX_DEPTH: usize = 40;
/// Before a name that `\let` saved: not the definition it may have got since.
const ORIGINAL: char = '\u{E000}';
/// Definitions can call themselves without end.
const MAX_EXPANSIONS: usize = 100_000;
/// All the text that definitions may give: one that doubles its text would fill the memory.
const MAX_EXPANDED: usize = 16 << 20;
const MAX_OUTPUT: usize = 24 << 20;

/// What a document may take from its folder.
pub struct Files<'a> {
    /// A picture's address by its name, for `\includegraphics`.
    pub picture: &'a dyn Fn(&str) -> Option<String>,
    /// The text of a file by its name, for `\input` and `\bibliography`.
    pub text: &'a dyn Fn(&str) -> Option<String>,
}

/// The page, or None if the file only has definitions.
pub fn to_html(source: &str, files: &Files) -> Option<String> {
    let source = source.replace("\r\n", "\n");
    let mut tex = Tex::new(files);
    tex.document(&source);
    let mut second = Tex::new(files);
    second.labels = tex.new_labels;
    second.toc = tex.new_toc;
    second.numbers = tex.new_numbers;
    second.people = tex.new_people;
    second.cited = tex.cited;
    let body = second.document(&source);
    // A new document may still be empty.
    if !second.has_body && plain(&body).trim().is_empty() && !body.contains("data-tex") && !body.contains("<img") { return None; }
    let mut out = format!("<div class=\"tex-page\">{body}");
    if !second.notes.is_empty() {
        out.push_str("<ol class=\"tex-notes\">");
        for (i, note) in second.notes.iter().enumerate() {
            let n = i + 1;
            out.push_str(&format!("<li><a name=\"tex-note-{n}-\"></a>{note} <a href=\"#tex-mark-{n}-\" title=\"Back to the text\">↩</a></li>"));
        }
        out.push_str("</ol>");
    }
    if !second.unknown.is_empty() {
        let list: Vec<String> = second.unknown.iter().take(60).map(|c| format!("<code>\\{}</code>", esc(c))).collect();
        out.push_str(&format!("<details class=\"tex-unknown\"><summary>Commands not shown on this page: {}</summary>{}</details>", second.unknown.len(), list.join(" ")));
    }
    Some(out + "</div>")
}

/// A .bib file as a list of references.
pub fn bibliography_to_html(source: &str, files: &Files) -> String {
    let bib = bibtex::parse(source);
    let mut tex = Tex::new(files);
    tex.render(&bib.preamble, 1, false);
    let mut seen = HashSet::new();
    let list: String = bib.entries.iter().map(|e| {
        let twice = if seen.insert(e.key.to_lowercase()) { "" } else { " <b class=\"tex-missing\">This key is used twice</b>" };
        let text = tex.reference(&bibtex::with_parent(e, &bib.entries));
        format!("<li data-line=\"{}\"><code>{}</code> <small>{}</small>{twice}<div>{text}</div></li>", e.line, esc(&e.key), esc(&e.kind))
    }).collect();
    format!("<div class=\"tex-page\"><p class=\"tex-count\">{} {}</p><ol class=\"tex-bib\">{list}</ol></div>", bib.entries.len(), if bib.entries.len() == 1 { "reference" } else { "references" })
}

/// The text of a page, for counting its words.
pub fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => { inside = true; out.push(' '); }
            '>' if inside => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn esc(s: &str) -> String { crate::syntax::escape_html(s).replace('"', "&quot;") }

// ---- Reading ----

/// The text to read. What a definition stands for is put in front of the rest.
struct Reader { frames: Vec<(Vec<char>, usize)>, line: usize }

impl Reader {
    fn new(text: &str, line: usize) -> Self { Reader { frames: vec![(text.chars().collect(), 0)], line } }

    fn push(&mut self, text: &str) { if !text.is_empty() { self.frames.push((text.chars().collect(), 0)); } }

    fn peek(&mut self) -> Option<char> {
        loop {
            let (text, at) = self.frames.last()?;
            if let Some(c) = text.get(*at) { return Some(*c); }
            if self.frames.len() == 1 { return None; }
            self.frames.pop();
        }
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.frames.last_mut().unwrap().1 += 1;
        if c == '\n' && self.frames.len() == 1 { self.line += 1; }
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool { self.peek() == Some(c) && self.next().is_some() }

    fn rest(&mut self) -> &[char] { self.peek(); let (text, at) = self.frames.last().unwrap(); &text[*at..] }

    fn starts(&mut self, s: &str) -> bool { let rest = self.rest(); s.chars().enumerate().all(|(i, c)| rest.get(i) == Some(&c)) }

    fn skip(&mut self, n: usize) { for _ in 0..n { self.next(); } }

    /// A name after "\": letters, or one other character.
    fn word(&mut self) -> String {
        if self.eat(ORIGINAL) { return format!("{ORIGINAL}{}", self.word()); }
        let n = self.rest().iter().take_while(|c| c.is_ascii_alphabetic() || **c == '@').count();
        // "\@." is the command "\@".
        let n = if self.rest().first() == Some(&'@') && !self.rest().get(1).is_some_and(char::is_ascii_alphabetic) { 1 } else { n.max(1) };
        (0..n).filter_map(|_| self.next()).collect()
    }

    /// Spaces after a name, but not an empty line.
    fn after_word(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) { self.next(); }
        if self.peek() == Some('\n') && self.rest()[1..].iter().find(|c| !matches!(c, ' ' | '\t')) != Some(&'\n') {
            self.next();
            while matches!(self.peek(), Some(' ' | '\t')) { self.next(); }
        }
    }

    fn comment(&mut self) {
        while self.next().is_some_and(|c| c != '\n') {}
        while matches!(self.peek(), Some(' ' | '\t')) { self.next(); }
    }

    fn space(&mut self) {
        while let Some(c) = self.peek() {
            if c == '%' { self.comment(); } else if c.is_whitespace() { self.next(); } else { break; }
        }
    }

    /// Up to the brace that closes; the first has been read.
    fn braces(&mut self, comments: bool) -> String {
        let (mut out, mut open) = (String::new(), 1);
        while let Some(c) = self.next() {
            match c {
                '\\' => { out.push(c); out.extend(self.next()); continue; }
                '%' if comments => { self.comment(); continue; }
                '{' => open += 1,
                '}' => { open -= 1; if open == 0 { break; } }
                _ => {}
            }
            out.push(c);
        }
        out
    }

    fn arg(&mut self) -> String { self.argument(true) }
    /// For addresses, where "%" is no comment.
    fn raw_arg(&mut self) -> String { self.argument(false) }

    fn argument(&mut self, comments: bool) -> String {
        self.space();
        match self.peek() {
            Some('{') => { self.next(); self.braces(comments) }
            Some('\\') => { self.next(); format!("\\{}", self.word()) }
            Some('}') | None => String::new(),
            Some(c) => { self.next(); c.to_string() }
        }
    }

    /// `[…]`, if it is next.
    fn option(&mut self) -> Option<String> {
        let rest = self.rest();
        let n = rest.iter().take_while(|c| c.is_whitespace()).count();
        if rest.get(n) != Some(&'[') || rest[..n].iter().filter(|c| **c == '\n').count() > 1 { return None; }
        self.skip(n + 1);
        let (mut out, mut open) = (String::new(), 0);
        while let Some(c) = self.next() {
            match c {
                '\\' => { out.push(c); out.extend(self.next()); continue; }
                '%' => { self.comment(); continue; }
                '{' => open += 1,
                '}' => open -= 1,
                ']' if open <= 0 => break,
                _ => {}
            }
            out.push(c);
        }
        Some(out)
    }

    fn until(&mut self, end: &str) -> String {
        let mut out = String::new();
        while self.peek().is_some() {
            if self.starts(end) { self.skip(end.chars().count()); break; }
            out.extend(self.next());
        }
        out
    }

    /// A formula up to `end`, which may be escaped or in braces.
    fn math_until(&mut self, end: &str) -> String {
        let (mut out, mut open) = (String::new(), 0);
        while let Some(c) = self.peek() {
            if open <= 0 && self.starts(end) { self.skip(end.chars().count()); break; }
            self.next();
            match c {
                '\\' => { out.push(c); out.extend(self.next()); continue; }
                '%' => { self.comment(); continue; }
                '{' => open += 1,
                '}' => open -= 1,
                _ => {}
            }
            out.push(c);
        }
        out
    }
}

// ---- Writing ----

/// Paragraphs. Bold and the like go on in the next one.
#[derive(Default)]
struct Flow { html: String, par: String, styles: Vec<(String, String)>, groups: Vec<usize>, line: usize }

impl Flow {
    fn text(&mut self, s: &str, line: usize) {
        if self.par.is_empty() {
            if s.trim_matches([' ', '\n']).is_empty() { return; }
            self.line = line;
            for (open, _) in &self.styles { self.par.push_str(open); }
        }
        self.par.push_str(s);
    }

    fn flush(&mut self) {
        if self.par.is_empty() { return; }
        for (_, close) in self.styles.iter().rev() { self.par.push_str(close); }
        let par = std::mem::take(&mut self.par);
        if !plain(&par).trim_matches([' ', '\n']).is_empty() || par.contains("<img") || par.contains("data-tex") {
            let tag = if par.contains("<table") { "div" } else { "p" };
            self.html.push_str(&format!("<{tag} data-line=\"{}\">{}</{tag}>\n", self.line, par.trim_matches([' ', '\n'])));
        } else if par.contains("<a name") { self.html.push_str(&par); }
    }

    fn block(&mut self, html: &str) { self.flush(); self.html.push_str(html); }

    fn style(&mut self, open: &str, close: &str) {
        if self.styles.len() >= 60 { return; } // every paragraph repeats them
        if !self.par.is_empty() { self.par.push_str(open); }
        self.styles.push((open.into(), close.into()));
    }

    fn end_group(&mut self) {
        let Some(n) = self.groups.pop() else { return };
        while self.styles.len() > n {
            let (_, close) = self.styles.pop().unwrap();
            if !self.par.is_empty() { self.par.push_str(&close); }
        }
    }

    fn finish(mut self, block: bool) -> String {
        if !block && self.html.is_empty() {
            for (_, close) in self.styles.iter().rev() { if !self.par.is_empty() { self.par.push_str(close); } }
            return self.par;
        }
        self.flush();
        self.html
    }
}

#[derive(Clone)]
struct Macro { args: usize, default: Option<String>, /** `\def\x#1.#2`: what is between them. */ pattern: Option<String>, body: String }

#[derive(Clone)]
struct Theorem { title: String, counter: Option<String> }

struct Tex<'a> {
    files: &'a Files<'a>,
    macros: HashMap<String, Macro>,
    environments: HashMap<String, (Macro, String)>,
    theorems: HashMap<String, Theorem>,
    counters: HashMap<String, i64>,
    /// A counter → the one that sets it back.
    within: HashMap<String, String>,
    switches: HashMap<String, bool>,
    /// Name → what a reference to it says, and what it is.
    labels: HashMap<String, (String, String)>,
    new_labels: HashMap<String, (String, String)>,
    /// What a `\label` here would name.
    current: (String, String),
    toc: Vec<(usize, String, String)>,
    new_toc: Vec<(usize, String, String)>,
    numbers: HashMap<String, String>,
    new_numbers: HashMap<String, String>,
    /// The names for `\citet`.
    people: HashMap<String, String>,
    new_people: HashMap<String, String>,
    cited: Vec<String>,
    cite_all: bool,
    bib_files: Vec<String>,
    bib_style: String,
    notes: Vec<String>,
    unknown: BTreeSet<String>,
    title: String, author: String, date: Option<String>,
    chapters: bool, appendix: bool,
    picture_folders: Vec<String>,
    float: &'static str,
    body: Option<String>,
    has_body: bool,
    expansions: usize, expanded: usize, depth: usize, files_open: usize, written: usize, list_depth: usize,
}

const VERBATIM: &[&str] = &["verbatim", "verbatim*", "Verbatim", "BVerbatim", "lstlisting", "minted", "alltt", "comment", "filecontents", "filecontents*"];
const MATH: &[&str] = &["math", "displaymath", "equation", "equation*", "align", "align*", "gather", "gather*", "multline", "multline*", "flalign", "flalign*", "alignat", "alignat*", "eqnarray", "eqnarray*", "dmath", "dmath*"];
const DRAWINGS: &[&str] = &["tikzpicture", "pgfpicture", "picture", "pspicture", "tikzcd", "circuitikz", "forest", "asy"];
/// Without anything to see here, and how many arguments each has.
const IGNORED: &[(usize, &[&str])] = &[
    (0, &["noindent", "indent", "centering", "raggedright", "raggedleft", "newpage", "clearpage", "cleardoublepage", "pagebreak", "nopagebreak", "linebreak", "nolinebreak", "vfill", "hfill", "hfil", "vfil", "hrulefill", "dotfill", "sloppy", "fussy", "frontmatter", "mainmatter", "backmatter", "makeatletter", "makeatother", "makeindex", "makeglossaries", "printindex", "listoffigures", "listoftables",
        "protect", "relax", "global", "long", "outer", "allowbreak", "@", "/", "-", "strut", "null", "leavevmode", "ignorespaces", "unskip", "bigskip", "medskip", "smallskip", "goodbreak", "filbreak", "eject", "nonumber", "notag", "singlespacing", "onehalfspacing", "doublespacing", "maketitlepage", "flushbottom", "raggedbottom", "twocolumn", "onecolumn", "normalfont", "rmfamily", "sffamily", "upshape", "mdseries", "rm", "sf", "selectfont", "tiny", "scriptsize", "footnotesize", "small", "normalsize", "large", "Large", "LARGE", "huge", "Huge", "boldmath", "unboldmath", "displaystyle", "textstyle",
        "hline", "toprule", "midrule", "bottomrule", "endhead", "endfirsthead", "endfoot", "endlastfoot", "arraybackslash", "tabularnewline", "fi", "endinput", "bye", "end@float", "pause", "titlepage", "break", "nobreak", "obeylines", "nocorr", "phantomsection", "smallbreak", "medbreak", "bigbreak", "begingroup", "endgroup", "newblock", "hss", "vss", "ExplSyntaxOn", "ExplSyntaxOff", "and"]),
    (1, &["vspace", "hspace", "pagestyle", "thispagestyle", "pagenumbering", "usetheme", "usecolortheme", "usefonttheme", "geometry", "hypersetup", "lstset", "tikzset", "pgfplotsset", "usetikzlibrary", "sisetup", "captionsetup", "cline", "cmidrule", "index", "glossary", "hyphenation", "phantom", "hphantom", "vphantom", "color", "columncolor", "rowcolor", "cellcolor", "linespread", "enlargethispage", "includeonly", "newlength", "newsavebox", "usebox", "setmainfont", "setsansfont", "setmonofont", "setmathfont", "setdefaultlanguage", "setotherlanguage", "selectlanguage", "NeedsTeXFormat", "ProvidesPackage", "ProvidesClass", "ProvidesFile", "LoadClass", "theoremstyle", "excludecomment", "includecomment", "institute", "subtitle", "noalign", "pdfbookmark", "logo", "AtBeginDocument", "AtEndDocument", "DeclareGraphicsExtensions", "suppressfloats", "extracolsep", "stretch", "usemintedstyle", "setlist", ]),
    (2, &["setlength", "addtolength", "settowidth", "settoheight", "fontsize", "rule", "markboth", "setbeamercolor", "setbeamerfont", "setbeamertemplate", "PassOptionsToPackage", "newcolumntype", "DeclareUnicodeCharacter", "addtocontents", "sbox", "savebox", "DeclareFieldFormat", "colorlet"]),
    (3, &["definecolor", "addcontentsline", "crefname", "Crefname", "titlespacing", ]),
    (5, &["titleformat"]),
];
const SYMBOLS: &[(&str, &str)] = &[
    ("ldots", "…"), ("dots", "…"), ("textellipsis", "…"), ("copyright", "©"), ("textcopyright", "©"), ("textregistered", "®"), ("texttrademark", "™"), ("S", "§"), ("P", "¶"), ("dag", "†"), ("ddag", "‡"), ("pounds", "£"), ("textsterling", "£"), ("euro", "€"), ("texteuro", "€"), ("EUR", "€"), ("textyen", "¥"), ("textcent", "¢"), ("textdegree", "°"), ("degree", "°"),
    ("ss", "ß"), ("ae", "æ"), ("AE", "Æ"), ("oe", "œ"), ("OE", "Œ"), ("o", "ø"), ("O", "Ø"), ("aa", "å"), ("AA", "Å"), ("l", "ł"), ("L", "Ł"), ("i", "ı"), ("j", "ȷ"), ("dh", "ð"), ("DH", "Ð"), ("th", "þ"), ("TH", "Þ"), ("dj", "đ"), ("DJ", "Đ"), ("ng", "ŋ"), ("NG", "Ŋ"),
    ("textbackslash", "\\"), ("textasciitilde", "~"), ("textasciicircum", "^"), ("textunderscore", "_"), ("textbar", "|"), ("textless", "&lt;"), ("textgreater", "&gt;"), ("textbraceleft", "{"), ("textbraceright", "}"), ("textdollar", "$"), ("lbrace", "{"), ("rbrace", "}"), ("textquotedblleft", "“"), ("textquotedblright", "”"), ("textquoteleft", "‘"), ("textquoteright", "’"), ("textquotesingle", "'"), ("guillemotleft", "«"), ("guillemotright", "»"), ("og", "« "), ("fg", " »"), ("textendash", "–"), ("textemdash", "—"), ("textbullet", "•"), ("textperiodcentered", "·"), ("textasteriskcentered", "*"), ("textquestiondown", "¿"), ("textexclamdown", "¡"), ("slash", "/"), ("textrightarrow", "→"), ("textleftarrow", "←"), ("checkmark", "✓"), ("textmu", "µ"), ("textonehalf", "½"), ("textpm", "±"), ("texttimes", "×"), ("textordmasculine", "º"), ("textordfeminine", "ª"), ("ier", "er"), ("no", "nº"),
    ("quad", "\u{2003}"), ("qquad", "\u{2003}\u{2003}"), ("enspace", "\u{2002}"), ("enskip", "\u{2002}"), ("thinspace", "\u{2009}"), (",", "\u{2009}"), (";", "\u{2005}"), (":", "\u{2005}"), ("!", ""), ("space", " "), (" ", " "), ("\n", " "), ("\t", " "), ("nobreakspace", "\u{a0}"), ("qed", "∎"), ("qedhere", "∎"), ("qedsymbol", "∎"), ("&", "&amp;"), ("%", "%"), ("$", "$"), ("#", "#"), ("_", "_"), ("{", "{"), ("}", "}"),
    ("LaTeX", "<span class=\"tex-logo\">L<sup>a</sup>T<sub>e</sub>X</span>"), ("TeX", "<span class=\"tex-logo\">T<sub>e</sub>X</span>"), ("LaTeXe", "<span class=\"tex-logo\">L<sup>a</sup>T<sub>e</sub>X</span>\u{2009}2ε"), ("BibTeX", "Bib<span class=\"tex-logo\">T<sub>e</sub>X</span>"), ("XeLaTeX", "XeLaTeX"), ("LuaLaTeX", "LuaLaTeX"), ("XeTeX", "XeTeX"), ("pdfLaTeX", "pdfLaTeX"),
];
/// Text of one argument in tags.
const WRAPPED: &[(&str, &str, &str)] = &[
    ("textbf", "<b>", "</b>"), ("textit", "<i>", "</i>"), ("emph", "<em>", "</em>"), ("textsl", "<i>", "</i>"), ("texttt", "<code>", "</code>"), ("underline", "<u>", "</u>"), ("uline", "<u>", "</u>"), ("ul", "<u>", "</u>"), ("sout", "<s>", "</s>"), ("st", "<s>", "</s>"), ("hl", "<mark>", "</mark>"), ("textsc", "<span class=\"tex-sc\">", "</span>"), ("textsuperscript", "<sup>", "</sup>"), ("textsubscript", "<sub>", "</sub>"), ("fbox", "<span class=\"tex-box\">", "</span>"), ("framebox", "<span class=\"tex-box\">", "</span>"), ("boxed", "<span class=\"tex-box\">", "</span>"),
    ("textrm", "", ""), ("textsf", "", ""), ("textup", "", ""), ("textmd", "", ""), ("textnormal", "", ""), ("mbox", "", ""), ("makebox", "", ""), ("text", "", ""), ("alert", "<b>", "</b>"), ("structure", "<b>", "</b>"), ("term", "", ""), ("foreignquote", "“", "”"), ("enquote", "“", "”"), ("say", "“", "”"), ("path", "<code>", "</code>"), ("textquote", "“", "”"), ("smash", "", ""), ("centerline", "<span class=\"tex-center\">", "</span>"), ("leftline", "", ""), ("rightline", "", ""), ("footnotetext", "<small>", "</small>"), ("marginpar", "<small class=\"tex-margin\">", "</small>"), ("todo", "<mark>", "</mark>"), ("gls", "", ""), ("Gls", "", ""), ("glspl", "", ""), ("ac", "", ""), ("acs", "", ""), ("acl", "", ""), ("acrshort", "", ""), ("acrlong", "", ""),
];
const SWITCHED: &[(&str, &str, &str)] = &[("bf", "<b>", "</b>"), ("bfseries", "<b>", "</b>"), ("it", "<i>", "</i>"), ("itshape", "<i>", "</i>"), ("sl", "<i>", "</i>"), ("slshape", "<i>", "</i>"), ("em", "<em>", "</em>"), ("tt", "<code>", "</code>"), ("ttfamily", "<code>", "</code>"), ("sc", "<span class=\"tex-sc\">", "</span>"), ("scshape", "<span class=\"tex-sc\">", "</span>")];
const SECTIONS: &[&str] = &["part", "chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph"];
const UNITS: &[(&str, &str)] = &[("kilo", "k"), ("milli", "m"), ("micro", "µ"), ("nano", "n"), ("pico", "p"), ("centi", "c"), ("deci", "d"), ("hecto", "h"), ("mega", "M"), ("giga", "G"), ("tera", "T"), ("meter", "m"), ("metre", "m"), ("gram", "g"), ("kilogram", "kg"), ("second", "s"), ("minute", "min"), ("hour", "h"), ("day", "d"), ("ampere", "A"), ("volt", "V"), ("watt", "W"), ("joule", "J"), ("newton", "N"), ("pascal", "Pa"), ("bar", "bar"), ("kelvin", "K"), ("celsius", "°C"), ("degreeCelsius", "°C"), ("degree", "°"), ("mole", "mol"), ("hertz", "Hz"), ("ohm", "Ω"), ("farad", "F"), ("tesla", "T"), ("coulomb", "C"), ("liter", "L"), ("litre", "L"), ("electronvolt", "eV"), ("byte", "B"), ("bit", "bit"), ("percent", "%"), ("radian", "rad"), ("candela", "cd"), ("squared", "²"), ("cubed", "³"),
    ("km", "km"), ("m", "m"), ("cm", "cm"), ("mm", "mm"), ("um", "µm"), ("nm", "nm"), ("kg", "kg"), ("g", "g"), ("mg", "mg"), ("s", "s"), ("ms", "ms"), ("us", "µs"), ("ns", "ns"), ("Hz", "Hz"), ("kHz", "kHz"), ("MHz", "MHz"), ("GHz", "GHz"), ("V", "V"), ("A", "A"), ("W", "W"), ("J", "J"), ("N", "N"), ("Pa", "Pa"), ("K", "K"), ("mol", "mol"), ("L", "L")];

fn accent(name: &str) -> Option<char> {
    Some(match name { "'" => '\u{301}', "`" => '\u{300}', "^" => '\u{302}', "\"" => '\u{308}', "~" => '\u{303}', "=" => '\u{304}', "." => '\u{307}', "u" => '\u{306}', "v" => '\u{30C}', "H" => '\u{30B}', "c" => '\u{327}', "k" => '\u{328}', "r" => '\u{30A}', "b" => '\u{331}', "d" => '\u{323}', _ => return None })
}

fn roman(mut n: i64) -> String {
    let mut out = String::new();
    if !(1..4000).contains(&n) { return n.to_string(); }
    for (value, sign) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] { while n >= value { out.push_str(sign); n -= value; } }
    out
}

fn counted(style: &str, n: i64) -> String {
    let letter = |first: u8| if (1..=26).contains(&n) { ((first + n as u8 - 1) as char).to_string() } else { n.to_string() };
    match style { "roman" => roman(n), "Roman" => roman(n).to_uppercase(), "alph" => letter(b'a'), "Alph" => letter(b'A'), _ => n.to_string() }
}

/// "a=b, c={d,e}" → its values by name.
fn options(text: &str) -> HashMap<String, String> {
    let (mut parts, mut open) = (vec![String::new()], 0);
    for c in text.chars() {
        match c { '{' => open += 1, '}' => open -= 1, ',' if open == 0 => { parts.push(String::new()); continue; } _ => {} }
        parts.last_mut().unwrap().push(c);
    }
    parts.iter().map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| {
        let v = v.trim();
        (k.trim().to_string(), v.strip_prefix('{').and_then(|v| v.strip_suffix('}')).unwrap_or(v).to_string())
    }).collect()
}

/// A length as CSS, relative to the text where TeX has it so.
fn css_length(text: &str) -> Option<String> {
    let text = text.trim();
    let n = text.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(text.len());
    let (number, unit) = (if n == 0 { 1.0 } else { text[..n].parse::<f64>().ok()? }, text[n..].trim());
    match unit {
        "\\textwidth" | "\\linewidth" | "\\columnwidth" | "\\hsize" | "\\paperwidth" => Some(format!("{}%", (number * 100.0).round().clamp(1.0, 100.0))),
        "cm" | "mm" | "in" | "pt" | "em" | "ex" if n > 0 => Some(format!("{number}{unit}")),
        _ => None,
    }
}

/// Splits at commands or signs that are not in braces, an environment or a comment.
fn split_top(text: &str, line: usize, is_mark: &mut dyn FnMut(&str) -> bool) -> Vec<(String, String, usize)> {
    let mut r = Reader::new(text, line);
    let mut parts = vec![(String::new(), String::new(), line)];
    let (mut braces, mut environments) = (0i32, 0i32);
    while let Some(c) = r.next() {
        let mut piece = c.to_string();
        match c {
            '\\' => {
                let word = r.word();
                piece.push_str(&word);
                if word == "verb" || word == "lstinline" {
                    if let Some(mark) = r.next() { piece.push(mark); piece += &r.until(&mark.to_string()); piece.push(mark); }
                }
                if word == "begin" { environments += 1; }
                if word == "end" { environments -= 1; }
            }
            '%' => { r.comment(); piece = "%\n".into(); }
            '{' => braces += 1,
            '}' => braces -= 1,
            _ => {}
        }
        if braces <= 0 && environments <= 0 && is_mark(&piece) { parts.push((piece, String::new(), r.line)); } else { parts.last_mut().unwrap().1.push_str(&piece); }
    }
    parts
}

/// Puts `head` at the start of the first paragraph.
fn run_in(head: &str, html: &str) -> String {
    match html.strip_prefix("<p").and_then(|h| h.split_once('>')) { Some((attributes, rest)) => format!("<p{attributes}>{head} {rest}"), None => format!("<p>{head}</p>{html}") }
}

impl<'a> Tex<'a> {
    fn new(files: &'a Files<'a>) -> Self {
        let within = [("subsection", "section"), ("subsubsection", "subsection"), ("subfigure", "figure"), ("subtable", "table")].map(|(a, b)| (a.to_string(), b.to_string())).into();
        let theorems = [("theorem", "Theorem"), ("lemma", "Lemma"), ("corollary", "Corollary"), ("proposition", "Proposition"), ("definition", "Definition"), ("example", "Example"), ("remark", "Remark")].map(|(n, t)| (n.to_string(), Theorem { title: t.into(), counter: Some(n.into()) })).into();
        Tex {
            files, within, theorems, macros: HashMap::new(), environments: HashMap::new(), counters: HashMap::new(), switches: HashMap::new(), labels: HashMap::new(), new_labels: HashMap::new(), current: Default::default(), toc: Vec::new(), new_toc: Vec::new(), numbers: HashMap::new(), new_numbers: HashMap::new(), people: HashMap::new(), new_people: HashMap::new(),
            cited: Vec::new(), cite_all: false, bib_files: Vec::new(), bib_style: String::new(), notes: Vec::new(), unknown: BTreeSet::new(), title: String::new(), author: String::new(), date: None, chapters: false, appendix: false, picture_folders: vec![String::new()], float: "Figure", body: None, has_body: false, expansions: 0, expanded: 0, depth: 0, files_open: 0, written: 0, list_depth: 0,
        }
    }

    fn document(&mut self, source: &str) -> String {
        let all = self.render(source, 1, true);
        self.has_body = self.body.is_some();
        self.body.take().unwrap_or(all)
    }

    fn render(&mut self, text: &str, line: usize, block: bool) -> String {
        if self.depth >= MAX_DEPTH || self.written > MAX_OUTPUT { return esc(text); }
        self.depth += 1;
        let (mut reader, mut flow) = (Reader::new(text, line), Flow::default());
        self.run(&mut reader, &mut flow);
        self.depth -= 1;
        let html = flow.finish(block);
        self.written += html.len() / self.depth.max(1);
        html
    }

    fn inline(&mut self, text: &str, line: usize) -> String { self.render(text.trim(), line, false) }

    fn run(&mut self, r: &mut Reader, f: &mut Flow) {
        while let Some(c) = r.next() {
            let line = r.line;
            match c {
                '\\' => self.command(r, f),
                '{' => f.groups.push(f.styles.len()),
                '}' => f.end_group(),
                '%' => { r.comment(); if r.peek() == Some('\n') { f.flush(); } }
                '\n' => {
                    while matches!(r.peek(), Some(' ' | '\t')) { r.next(); }
                    if r.peek() == Some('\n') { f.flush(); } else { f.text(" ", line); }
                }
                ' ' | '\t' => { while matches!(r.peek(), Some(' ' | '\t')) { r.next(); } f.text(" ", line); }
                '$' if r.eat('$') => { let tex = r.math_until("$$"); self.display(&tex, None, f, line); }
                '$' => { let tex = r.math_until("$"); let html = self.formula(&tex, false); f.text(&html, line); }
                '~' => f.text("\u{a0}", line),
                '-' => { let n = if r.starts("--") { 2 } else { r.starts("-") as usize }; r.skip(n); f.text(["-", "–", "—"][n], line); }
                '`' => { let two = r.eat('`'); f.text(if two { "“" } else { "‘" }, line); }
                '\'' => { let two = r.eat('\''); f.text(if two { "”" } else { "’" }, line); }
                '&' => f.text(" ", line),
                '<' => f.text("&lt;", line),
                '>' => f.text("&gt;", line),
                '"' => f.text("&quot;", line),
                c => { let mut b = [0; 4]; f.text(c.encode_utf8(&mut b), line); }
            }
            if self.written + f.html.len() + f.par.len() > MAX_OUTPUT { return; }
        }
    }

    // ---- Counters, labels and definitions ----

    fn step(&mut self, counter: &str) {
        *self.counters.entry(counter.into()).or_default() += 1;
        let mut reset = vec![counter.to_string()];
        while let Some(parent) = reset.pop() {
            let inner: Vec<String> = self.within.iter().filter(|(c, p)| **p == parent && **c != counter).map(|(c, _)| c.clone()).collect();
            for c in inner { if self.counters.insert(c.clone(), 0).is_some_and(|n| n != 0) { reset.push(c); } }
        }
    }

    /// `\thesection` and the like.
    fn the(&mut self, counter: &str) -> String { self.the_at(counter, 0) }
    fn the_at(&mut self, counter: &str, depth: usize) -> String {
        if let Some(own) = self.macros.get(&format!("the{counter}")).filter(|m| m.args == 0).map(|m| m.body.clone()).filter(|_| self.depth < 20) { return plain(&self.inline(&own, 0)).trim().to_string(); }
        let n = self.counters.get(counter).copied().unwrap_or(0);
        let first = if self.chapters { "chapter" } else { "section" };
        let own = match counter { "part" => roman(n).to_uppercase(), c if c == first && self.appendix => counted("Alph", n), "subfigure" | "subtable" => format!("({})", counted("alph", n)), _ => n.to_string() };
        match self.within.get(counter).cloned().filter(|_| depth < 8) { Some(parent) => format!("{}{}{own}", self.the_at(&parent, depth + 1), if counter.starts_with("sub") && !counter.ends_with("section") { "" } else { "." }), None => own }
    }

    fn label(&mut self, name: &str) -> String {
        let name = name.trim();
        self.new_labels.insert(name.into(), self.current.clone());
        format!("<a name=\"tex:{}\"></a>", esc(name))
    }

    fn reference_to(&self, name: &str, kind: bool, brackets: bool) -> String {
        let name = name.trim();
        match self.labels.get(name) {
            Some((number, what)) => {
                let text = match (number.is_empty(), kind && !what.is_empty()) { (true, _) => "↗".to_string(), (_, true) => format!("{} {number}", esc(what)), _ => number.clone() };
                format!("<a href=\"#{}\">{}</a>", encode(&format!("tex:{name}")), if brackets { format!("({text})") } else { text })
            }
            None => format!("<span class=\"tex-missing\" title=\"There is no label {}\">??</span>", esc(name)),
        }
    }

    fn expand(&mut self, m: &Macro, r: &mut Reader) -> String {
        self.expansions += 1;
        if self.expansions > MAX_EXPANSIONS { return String::new(); }
        let mut args: Vec<String> = Vec::new();
        if let Some(pattern) = &m.pattern {
            let pieces: Vec<&str> = pattern.split('#').collect();
            for piece in &pieces[1..] {
                let end = piece.get(1..).unwrap_or("");
                args.push(if end.is_empty() { r.arg() } else { r.until(end) });
            }
        } else {
            if let Some(default) = &m.default { args.push(r.option().unwrap_or_else(|| default.clone())); }
            while args.len() < m.args { args.push(r.arg()); }
        }
        let mut out = String::with_capacity(m.body.len());
        let limit = MAX_EXPANDED.saturating_sub(self.expanded).min(1 << 20);
        let mut chars = m.body.chars();
        while let Some(c) = chars.next() {
            if out.len() > limit { self.expansions = MAX_EXPANSIONS; return String::new(); }
            if c != '#' { out.push(c); continue; }
            match chars.next() {
                Some(d) if d.is_ascii_digit() => out.push_str(args.get((d as usize).wrapping_sub('1' as usize)).map_or("", String::as_str)),
                Some('#') => out.push('#'),
                other => out.extend(other),
            }
        }
        if out.len() > limit { self.expansions = MAX_EXPANSIONS; return String::new(); }
        self.expanded += out.len();
        out
    }

    /// `\newcommand{\x}[2][default]{…}`
    fn definition(&mut self, r: &mut Reader, how: &str) {
        r.eat('*');
        let name = r.arg().trim().trim_start_matches('\\').to_string();
        let m = if how.contains("Document") {
            let spec = r.arg();
            let mut spec = Reader::new(&spec, 0);
            let (mut args, mut default) = (0, None);
            while let Some(c) = spec.next() {
                match c { 'm' => args += 1, 'o' | 'O' => { let d = if c == 'O' { spec.arg() } else { String::new() }; if args == 0 { default = Some(d); } args += 1; } _ => {} }
            }
            Macro { args, default, pattern: None, body: r.arg() }
        } else {
            let args = r.option().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
            Macro { args, default: r.option(), pattern: None, body: r.arg() }
        };
        if name.is_empty() || (how.starts_with("provide") && self.macros.contains_key(&name)) { return; }
        self.macros.insert(name, m);
    }

    /// To the `\else` or `\fi` of a condition; true if at an `\else`.
    fn skip_condition(&mut self, r: &mut Reader, stop_at_else: bool) -> bool {
        let mut open = 0;
        while let Some(c) = r.next() {
            if c == '%' { r.comment(); }
            if c != '\\' { continue; }
            match r.word().as_str() {
                "fi" => { if open == 0 { return false; } open -= 1; }
                "else" if open == 0 && stop_at_else => return true,
                w if w.starts_with("if") && !["iff", "ifthenelse"].contains(&w) => open += 1,
                _ => {}
            }
        }
        false
    }

    // ---- Formulas ----

    /// With the document's own definitions written out, as KaTeX does not know them.
    fn own_math(&mut self, tex: &str) -> String {
        let mut r = Reader::new(tex, 0);
        let mut out = String::with_capacity(tex.len());
        while let Some(c) = r.next() {
            if c == '%' { r.comment(); continue; }
            if c != '\\' { out.push(c); continue; }
            let word = r.word();
            if let Some(m) = self.macros.get(&word).cloned() {
                let text = self.expand(&m, &mut r);
                if out.len() < MAX_OUTPUT { r.push(&text); }
                continue;
            }
            let word = word.trim_start_matches(ORIGINAL).to_string();
            match word.as_str() {
                "label" => { r.arg(); } // `display` has read them
                "ref" | "eqref" => {
                    let name = r.arg();
                    let number = self.labels.get(name.trim()).map_or("??".to_string(), |(n, _)| plain(n).trim().to_string());
                    out.push_str(&if word == "ref" { format!("\\text{{{number}}}") } else { format!("\\text{{({number})}}") });
                }
                "nonumber" | "notag" | "displaybreak" | "allowdisplaybreaks" => {}
                "ensuremath" | "mathbbm@" => { let text = r.arg(); r.push(&text); }
                "mathbbm" | "mathds" => out.push_str("\\mathbb"),
                "bm" => out.push_str("\\boldsymbol"),
                "SI" | "qty" | "num" | "si" | "unit" | "ang" => { let text = self.quantity(&word, &mut r); out.push_str(&format!("\\text{{{text}}}")); }
                _ => {
                    out.push('\\');
                    out.push_str(&word);
                    // A definition's text may end in a name.
                    if word.ends_with(|c: char| c.is_ascii_alphabetic()) && r.peek().is_some_and(|c| c.is_ascii_alphabetic()) { out.push(' '); }
                }
            }
        }
        out
    }

    fn formula(&mut self, tex: &str, display: bool) -> String {
        let tex = self.own_math(tex);
        if tex.trim().is_empty() { return String::new(); }
        let tex = encode(tex.trim());
        if display { format!("<div class=\"math-block\" data-tex=\"{tex}\"></div>") } else { format!("<span class=\"math-inline\" data-tex=\"{tex}\"></span>") }
    }

    /// A formula of its own; `name`: its environment.
    fn display(&mut self, tex: &str, name: Option<&str>, f: &mut Flow, line: usize) {
        let kind = name.unwrap_or("displaymath");
        let numbered = !kind.ends_with('*') && !["displaymath", "math"].contains(&kind);
        let base = kind.trim_end_matches('*');
        let mut anchors = String::new();
        let mut number = |tex: &mut Tex, text: &str| {
            for (i, _) in text.match_indices("\\label") {
                let name = Reader::new(&text[i + 6..], 0).arg();
                anchors.push_str(&tex.label(&name));
            }
        };
        let own_tag = |text: &str| text.contains("\\tag");
        let tex = if ["align", "gather", "flalign", "alignat", "eqnarray"].contains(&base) {
            let (text, columns) = if base == "alignat" { let mut r = Reader::new(tex, 0); r.arg(); (r.rest().iter().collect::<String>(), "") } else { (tex.to_string(), "") };
            let rows = split_top(&text, line, &mut |p| p == "\\\\");
            let mut out = Vec::new();
            for (_, row, _) in rows {
                let row = row.trim_start_matches('*').trim().to_string();
                if row.is_empty() { continue; }
                let tag = if numbered && !own_tag(&row) && !row.contains("\\nonumber") && !row.contains("\\notag") {
                    self.step("equation");
                    let n = self.the("equation");
                    self.current = (n.clone(), "Equation".into());
                    format!(" \\tag{{{n}}}")
                } else { String::new() };
                number(self, &row);
                // "a &=& b" has one sign more than here.
                let row = if base == "eqnarray" { let parts: Vec<String> = split_top(&row, 0, &mut |p| p == "&").into_iter().map(|p| p.1).collect(); if parts.len() == 3 { format!("{} &{} {}", parts[0], parts[1], parts[2]) } else { row } } else { row };
                out.push(format!("{row}{tag}"));
            }
            let shown = if base == "gather" { "gather*" } else { "align*" };
            format!("\\begin{{{shown}}}{columns}{}\\end{{{shown}}}", out.join(" \\\\ "))
        } else {
            let tag = if numbered && !own_tag(tex) {
                self.step("equation");
                let n = self.the("equation");
                self.current = (n.clone(), "Equation".into());
                format!(" \\tag{{{n}}}")
            } else { String::new() };
            number(self, tex);
            if base == "multline" { format!("\\begin{{gather*}}{tex}{tag}\\end{{gather*}}") } else if tex.contains("\\\\") && !tex.contains("\\begin") { format!("\\begin{{gathered}}{tex}\\end{{gathered}}{tag}") } else { format!("{tex}{tag}") }
        };
        let html = self.formula(&tex, true);
        f.block(&format!("{anchors}<div data-line=\"{line}\">{html}</div>\n"));
    }

    fn quantity(&mut self, word: &str, r: &mut Reader) -> String {
        r.option();
        let number = |s: String| s.replace('e', " × 10^").replace("+-", " ± ").replace('-', "−");
        let unit = |r: &mut Reader| {
            let text = r.arg();
            let mut r = Reader::new(&text, 0);
            let mut out = String::new();
            while let Some(c) = r.next() {
                if c != '\\' { out.push(match c { '.' | '~' => '·', c => c }); continue; }
                let word = r.word();
                if word == "per" { out.push('/'); continue; }
                out.push_str(UNITS.iter().find(|(n, _)| *n == word).map_or(word.as_str(), |(_, u)| u));
            }
            out
        };
        match word { "num" => number(r.arg()), "ang" => format!("{}°", r.arg()), "si" | "unit" => unit(r), _ => { let n = number(r.arg()); format!("{n}\u{a0}{}", unit(r)) } }
    }

    // ---- Commands ----

    fn command(&mut self, r: &mut Reader, f: &mut Flow) {
        let line = r.line;
        let word = r.word();
        let is_name = word.starts_with(|c: char| c.is_ascii_alphabetic());
        if is_name && word != "verb" { r.after_word(); }
        if let Some(m) = self.macros.get(&word).cloned() {
            let text = self.expand(&m, r);
            r.push(&text);
            return;
        }
        let word = word.trim_start_matches(ORIGINAL).to_string();
        if let Some(mark) = accent(&word).filter(|_| is_name || r.peek().is_some_and(|c| c == '{' || c == '\\' || c.is_alphabetic())) {
            let base = r.arg();
            let base = base.trim().replace("\\i", "i").replace("\\j", "j");
            let mut chars = base.chars();
            let first: String = chars.next().map(|c| [c, mark].iter().collect::<String>().nfc().collect()).unwrap_or_default();
            f.text(&esc(&(first + chars.as_str())), line);
            return;
        }
        if let Some((_, text)) = SYMBOLS.iter().find(|(n, _)| *n == word) { f.text(text, line); return; }
        if let Some((_, open, close)) = WRAPPED.iter().find(|(n, ..)| *n == word) {
            r.option();
            let arg = r.arg();
            let html = self.render(&arg, line, false);
            f.text(&format!("{open}{html}{close}"), line);
            return;
        }
        if let Some((_, open, close)) = SWITCHED.iter().find(|(n, ..)| *n == word) { f.style(open, close); return; }
        if SECTIONS.contains(&&*word) { self.section(&word, r, f, line); return; }
        match word.as_str() {
            "begin" => { let name = r.arg(); self.environment(name.trim(), r, f, line); }
            "end" => { r.arg(); }
            "par" | "endgraf" => f.flush(),
            "\\" | "newline" => { r.eat('*'); r.option(); f.text("<br>", line); }
            "(" => { let tex = r.math_until("\\)"); let html = self.formula(&tex, false); f.text(&html, line); }
            "[" => { let tex = r.math_until("\\]"); self.display(&tex, None, f, line); }
            "ensuremath" => { let tex = r.arg(); let html = self.formula(&tex, false); f.text(&html, line); }
            "verb" | "lstinline" | "mintinline" => {
                r.eat('*');
                if word != "verb" { r.option(); }
                if word == "mintinline" { r.arg(); }
                let code = match r.next() { Some('{') => r.braces(false), Some(mark) => r.until(&mark.to_string()), None => String::new() };
                f.text(&format!("<code>{}</code>", esc(&code)), line);
            }

            "newcommand" | "renewcommand" | "providecommand" | "DeclareRobustCommand" | "NewDocumentCommand" | "RenewDocumentCommand" | "DeclareDocumentCommand" | "ProvideDocumentCommand" => self.definition(r, &word),
            "DeclareMathOperator" => {
                let star = if r.eat('*') { "*" } else { "" };
                let (name, text) = (r.arg(), r.arg());
                self.macros.insert(name.trim().trim_start_matches('\\').into(), Macro { args: 0, default: None, pattern: None, body: format!("\\operatorname{star}{{{text}}}") });
            }
            "def" | "gdef" | "edef" | "xdef" => {
                if !r.eat('\\') { return; }
                let name = r.word();
                let mut pattern = String::new();
                while r.peek().is_some_and(|c| c != '{') { pattern.extend(r.next()); }
                let pattern = pattern.trim_start().to_string();
                let args = pattern.matches('#').count();
                let simple = pattern.trim().chars().all(|c| c == '#' || c.is_ascii_digit());
                let body = r.arg();
                self.macros.insert(name, Macro { args, default: None, pattern: (!simple).then_some(pattern), body });
            }
            "let" => {
                let name = r.arg();
                r.space();
                r.eat('=');
                let to = r.arg();
                let name = name.trim_start_matches('\\').to_string();
                let m = self.macros.get(to.trim_start_matches('\\')).cloned().unwrap_or_else(|| Macro { args: 0, default: None, pattern: None, body: match to.strip_prefix('\\') { Some(n) => format!("\\{ORIGINAL}{n}"), None => to.clone() } });
                if to.trim_start_matches('\\') != name { self.macros.insert(name, m); }
            }
            "newenvironment" | "renewenvironment" => {
                r.eat('*');
                let name = r.arg();
                let args = r.option().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
                let m = Macro { args, default: r.option(), pattern: None, body: r.arg() };
                let end = r.arg();
                self.environments.insert(name.trim().into(), (m, end));
            }
            "newtheorem" => {
                let plain_name = r.eat('*');
                let name = r.arg().trim().to_string();
                let shared = r.option();
                let title = r.arg();
                let within = r.option();
                let counter = if plain_name { None } else { Some(shared.unwrap_or_else(|| name.clone()).trim().to_string()) };
                if let (Some(c), Some(parent)) = (&counter, within) { self.within.insert(c.clone(), parent.trim().into()); }
                self.theorems.insert(name, Theorem { title, counter });
            }
            "newcounter" => { let c = r.arg(); self.counters.insert(c.clone(), 0); if let Some(p) = r.option() { self.within.insert(c, p); } }
            "setcounter" | "addtocounter" => {
                let (c, n) = (r.arg(), r.arg().trim().parse::<i64>().unwrap_or(0).clamp(-1_000_000, 1_000_000));
                let old = self.counters.entry(c).or_default();
                *old = if word == "setcounter" { n } else { (*old + n).clamp(-1_000_000, 1_000_000) };
            }
            "stepcounter" | "refstepcounter" => { let c = r.arg(); self.step(&c); let n = self.the(&c); if word.starts_with("ref") { self.current = (n, String::new()); } }
            "arabic" | "roman" | "Roman" | "alph" | "Alph" | "value" => { let c = r.arg(); f.text(&counted(&word, self.counters.get(c.trim()).copied().unwrap_or(0)), line); }
            "numberwithin" | "counterwithin" => { r.eat('*'); let (a, b) = (r.arg(), r.arg()); if a != b { self.within.insert(a, b); } }
            w if w.starts_with("the") && self.counters.contains_key(&w[3..]) => { let n = self.the(&w[3..]); f.text(&esc(&n), line); }

            "newif" => { let name = r.arg(); self.switches.insert(name.trim_start_matches("\\if").into(), false); }
            "iftrue" => {}
            "else" => { self.skip_condition(r, false); }
            w if w.starts_with("if") && w != "ifthenelse" => { let on = self.switches.get(&w[2..]).copied().unwrap_or(false); if !on { self.skip_condition(r, true); } }
            w if (w.ends_with("true") && self.switches.contains_key(&w[..w.len() - 4])) || (w.ends_with("false") && self.switches.contains_key(&w[..w.len() - 5])) => {
                let on = w.ends_with("true");
                self.switches.insert(w[..w.len() - if on { 4 } else { 5 }].into(), on);
            }

            "documentclass" | "documentstyle" => {
                r.option();
                let class = r.arg();
                self.chapters = ["book", "report", "memoir", "scrbook", "scrreprt", "thesis"].iter().any(|c| class.contains(c));
                if self.chapters { for c in ["section", "equation", "figure", "table"] { self.within.insert(c.into(), "chapter".into()); } }
            }
            "usepackage" | "RequirePackage" => {
                r.option();
                // Only the document's own packages are here, with its definitions.
                let before: HashSet<String> = self.macros.keys().cloned().collect();
                for name in r.arg().split(',') { self.include(&format!("{}.sty", name.trim()), None, line); }
                // How TeX itself works is not for here.
                self.macros.retain(|name, m| before.contains(name) || !(name.contains('@') || m.body.contains('@') || m.body.contains("\\expandafter")));
            }
            "input" | "include" | "subfile" | "subfileinclude" => {
                let name = if r.peek() == Some('{') { r.raw_arg() } else { let mut n = String::new(); while r.peek().is_some_and(|c| !c.is_whitespace()) { n.extend(r.next()); } n };
                let name = name.trim();
                let found = self.include(&format!("{name}.tex"), Some(f), line) || self.include(name, Some(f), line);
                if !found { f.block(&format!("<p class=\"tex-missing\" data-line=\"{line}\">The file {} was not found</p>", esc(name))); }
            }

            "title" => { r.option(); self.title = r.arg(); }
            "author" => { r.option(); let a = r.arg(); if !self.author.is_empty() { self.author.push_str(" \\and "); } self.author.push_str(&a); }
            "affil" | "affiliation" | "address" | "email" => { r.option(); let a = r.arg(); self.author.push_str(" \\\\ "); self.author.push_str(&a); }
            "date" => self.date = Some(r.arg()),
            "today" => f.text(&chrono::Local::now().format("%B %-d, %Y").to_string(), line),
            "maketitle" => {
                let (title, author) = (self.title.clone(), self.author.clone());
                let title = self.inline(&title, line);
                let authors: Vec<String> = split_top(&author, line, &mut |p| p == "\\and" || p == "\\And" || p == "\\AND").into_iter().map(|a| self.inline(&a.1, line)).filter(|a| !a.is_empty()).map(|a| format!("<span>{a}</span>")).collect();
                let date = self.date.clone().unwrap_or("\\today".into());
                let date = self.inline(&date, line);
                f.block(&format!("<header class=\"tex-title\"><h1>{title}</h1><div class=\"tex-authors\">{}</div><div>{date}</div></header>\n", authors.join("")));
            }
            "thanks" | "footnote" | "footnotemark" | "sidenote" => {
                r.option();
                let note = if word == "footnotemark" { String::new() } else { let a = r.arg(); self.inline(&a, line) };
                if note.is_empty() { return; }
                self.notes.push(note);
                let n = self.notes.len();
                f.text(&format!("<sup><a name=\"tex-mark-{n}-\"></a><a href=\"#tex-note-{n}-\">{n}</a></sup>"), line);
            }
            "tableofcontents" => {
                let list: String = self.toc.iter().filter(|t| t.0 < 5).map(|(level, id, title)| format!("<li style=\"margin-left:{}em\"><a href=\"#{id}\">{title}</a></li>", level * 3 / 2)).collect();
                f.block(&format!("<nav class=\"tex-toc\"><b>Contents</b><ul>{list}</ul></nav>\n"));
            }
            "appendix" => { self.appendix = true; self.counters.insert(if self.chapters { "chapter" } else { "section" }.into(), 0); }
            "beginsection" => { let title = r.until("\\par"); let title = title.split("\n\n").next().unwrap_or_default().to_string(); let html = self.inline(&title, line); f.block(&format!("<h2 data-line=\"{line}\">{html}</h2>")); }

            "label" => { let name = r.arg(); let html = self.label(&name); f.text(&html, line); if f.par.is_empty() { f.html.push_str(&html); } }
            "ref" | "pageref" | "autoref" | "cref" | "Cref" | "eqref" | "vref" | "subref" | "labelcref" => {
                r.eat('*');
                let names = r.arg();
                let kind = ["autoref", "cref", "Cref"].contains(&&*word);
                let list: Vec<String> = names.split(',').map(|n| self.reference_to(n, kind, word == "eqref")).collect();
                f.text(&list.join(", "), line);
            }
            "nameref" => { let name = r.arg(); let html = self.reference_to(&name, true, false); f.text(&html, line); }
            "hyperref" => {
                let to = r.option();
                let text = r.arg();
                let html = self.inline(&text, line);
                f.text(&match to { Some(to) => format!("<a href=\"#{}\">{html}</a>", encode(&format!("tex:{}", to.trim()))), None => html }, line);
            }
            "href" | "url" | "nolinkurl" => {
                r.option();
                let url = r.raw_arg().trim().replace("\\%", "%").replace("\\_", "_").replace("\\#", "#").replace("\\&", "&").replace("\\~{}", "~");
                let text = if word == "href" { let t = r.arg(); self.inline(&t, line) } else { esc(&url) };
                f.text(&link(&url, &text), line);
            }
            w if w.to_lowercase().contains("cite") => self.cite(&word, r, f, line),
            "bibliographystyle" => self.bib_style = r.arg(),
            "addbibresource" => { r.option(); let file = r.raw_arg(); self.bib_files.push(file.trim().into()); }
            "bibliography" => { let list = r.raw_arg(); self.bib_files.extend(list.split(',').map(|n| format!("{}.bib", n.trim().trim_end_matches(".bib")))); self.bibliography(f); }
            "printbibliography" => { r.option(); self.bibliography(f); }

            "includegraphics" | "includesvg" | "epsfig" => { r.eat('*'); let o = r.option().unwrap_or_default(); r.option(); let name = r.raw_arg(); let html = self.picture(name.trim(), &o); f.text(&html, line); }
            "graphicspath" => { let list = r.raw_arg(); let mut l = Reader::new(&list, 0); while l.peek().is_some() { let p = l.arg(); if !p.is_empty() { self.picture_folders.push(p.trim_start_matches("./").trim_end_matches('/').to_string() + "/"); } } }
            "caption" | "captionof" | "subcaption" => {
                let star = r.eat('*');
                if word == "captionof" { let kind = r.arg(); self.float = if kind == "table" { "Table" } else { "Figure" }; }
                r.option();
                let text = r.arg();
                let sub = self.float.starts_with("sub") || word == "subcaption";
                let counter = self.float.to_lowercase();
                let head = if star { String::new() } else if sub {
                    let n = counted("alph", self.counters.get(&counter).copied().unwrap_or(0));
                    format!("({n}) ")
                } else {
                    self.step(&counter);
                    let n = self.the(&counter);
                    self.current = (n.clone(), self.float.into());
                    format!("<b>{} {n}:</b> ", self.float)
                };
                let html = self.inline(&text, line);
                f.block(&format!("<figcaption>{head}{html}</figcaption>"));
            }
            "subfloat" | "subfigure" => {
                let caption = r.option().unwrap_or_default();
                let body = r.arg();
                self.sub_float(&format!("{body}\\caption{{{caption}}}"), f, line);
            }
            "multicolumn" | "multirow" => { r.arg(); r.arg(); let text = r.arg(); let html = self.inline(&text, line); f.text(&html, line); }
            "item" => { let mark = r.option(); let html = mark.map_or("•".to_string(), |m| self.inline(&m, line)); f.flush(); f.text(&format!("{html} "), line); }
            "textcolor" | "colorbox" => {
                r.option();
                let (color, text) = (r.arg(), r.arg());
                let html = self.render(&text, line, false);
                let known = word == "textcolor" && ["red", "blue", "green", "orange", "purple", "violet", "brown", "magenta", "teal", "gray"].contains(&color.trim());
                f.text(&if known { format!("<span class=\"tex-{}\">{html}</span>", color.trim()) } else { html }, line);
            }
            "parbox" => { r.option(); r.arg(); let text = r.arg(); let html = self.render(&text, line, false); f.text(&html, line); }
            "raisebox" | "scalebox" | "rotatebox" | "adjustbox" | "foreignlanguage" | "fcolorbox" | "texorpdfstring" => {
                r.option();
                let first = r.arg();
                if word == "fcolorbox" { r.arg(); }
                r.option();
                let mut text = r.arg();
                if word == "texorpdfstring" { text = first; }
                let html = self.render(&text, line, false);
                f.text(&html, line);
            }
            "resizebox" => { r.eat('*'); r.arg(); r.arg(); let text = r.arg(); let html = self.render(&text, line, false); f.text(&html, line); }
            "MakeUppercase" | "uppercase" | "MakeLowercase" | "lowercase" => { let text = r.arg(); let html = self.inline(&text, line); f.text(&format!("<span style=\"text-transform:{}\">{html}</span>", word.trim_start_matches("Make").to_lowercase()), line); }
            "SI" | "qty" | "num" | "si" | "unit" | "ang" => { let text = self.quantity(&word, r); f.text(&esc(&text), line); }
            "lstinputlisting" | "verbatiminput" => {
                r.option();
                let name = r.raw_arg();
                let text = (self.files.text)(name.trim());
                f.block(&match text { Some(t) => highlight_code(&t, name.rsplit('.').next().unwrap_or_default()), None => format!("<p class=\"tex-missing\">The file {} was not found</p>", esc(&name)) });
            }
            "frametitle" | "framesubtitle" => { let t = r.arg(); let html = self.inline(&t, line); f.block(&format!("<h3>{html}</h3>")); }
            "vskip" | "hskip" | "kern" | "baselineskip" | "parskip" | "parindent" | "hsize" | "vsize" => { r.eat('='); while r.peek().is_some_and(|c| c.is_ascii_alphanumeric() || " .-".contains(c)) { let c = r.next(); if c == Some(' ') && !r.rest().first().is_some_and(|c| c.is_ascii_digit()) { break; } } }
            "allowdisplaybreaks" | "addlinespace" => { r.option(); }
            _ => {
                match IGNORED.iter().find(|(_, names)| names.contains(&&*word)) {
                    Some((n, _)) => { r.eat('*'); if word == "cmidrule" && r.eat('(') { r.until(")"); } if *n > 0 { r.option(); } for _ in 0..*n { r.arg(); } }
                    None if is_name => { if !word.contains('@') && self.body.is_none() { self.unknown.insert(word); } r.eat('*'); r.option(); }
                    None => {}
                }
            }
        }
    }

    /// Reads another file of the document, for its text or only its definitions.
    fn include(&mut self, name: &str, f: Option<&mut Flow>, line: usize) -> bool {
        if self.files_open >= 8 || name.contains("://") { return true; }
        let Some(text) = (self.files.text)(name) else { return false };
        self.files_open += 1;
        // Its lines are not those of the open file, so all have the one of the command.
        let html = self.render(&text.replace("\r\n", "\n"), line, true);
        self.files_open -= 1;
        if let Some(f) = f {
            let mut fixed = String::with_capacity(html.len());
            for (i, part) in html.split(" data-line=\"").enumerate() {
                if i == 0 { fixed.push_str(part); } else { fixed.push_str(&format!(" data-line=\"{line}\"{}", part.split_once('"').map_or("", |(_, rest)| rest))); }
            }
            f.block(&fixed);
        }
        true
    }

    fn section(&mut self, word: &str, r: &mut Reader, f: &mut Flow, line: usize) {
        let star = r.eat('*');
        r.option();
        let title = r.arg();
        let level = SECTIONS.iter().position(|s| *s == word).unwrap();
        let number = if star || level > 4 { String::new() } else { self.step(word); self.the(word) };
        if !star { self.current = (number.clone(), match word { "part" => "Part", "chapter" => "Chapter", _ => "Section" }.into()); }
        let html = self.inline(&title, line);
        if level > 4 { f.flush(); f.text(&format!("<b>{html}</b>\u{2003}"), line); return; }
        let id = format!("tex-part-{}-", self.new_toc.len());
        let shown = if number.is_empty() { html.clone() } else { format!("<span class=\"tex-number\">{}</span> {html}", if word == "part" { format!("Part {number}") } else { number }) };
        if !star { self.new_toc.push((level.saturating_sub(if self.chapters { 1 } else { 2 }), id.clone(), html_without_links(&shown))); }
        let tag = (if self.chapters { level + 1 } else { level }).clamp(2, 6);
        f.block(&format!("<h{tag} data-line=\"{line}\"><a name=\"{id}\"></a>{shown}</h{tag}>\n"));
        if star { self.new_toc.push((99, id, String::new())); }
    }

    fn picture(&mut self, name: &str, options_text: &str) -> String {
        let name = name.trim_matches('"');
        let folders = self.picture_folders.clone();
        let endings = ["", ".png", ".jpg", ".jpeg", ".svg", ".webp", ".gif", ".PNG", ".JPG", ".tif", ".bmp"];
        let style = options(options_text).get("width").and_then(|w| css_length(w)).map(|w| format!(" style=\"width:{w}\"")).unwrap_or_default();
        for folder in &folders {
            for ending in endings {
                if let Some(src) = (self.files.picture)(&format!("{folder}{name}{ending}")) { return format!("<img src=\"{src}\" alt=\"{}\"{style}>", esc(name)); }
            }
        }
        format!("<span class=\"wiki-missing\" title=\"Not found, or a kind of picture that only the PDF can show\">🖼 {}</span>", esc(name))
    }

    // ---- Citations ----

    fn cite(&mut self, word: &str, r: &mut Reader, f: &mut Flow, line: usize) {
        r.eat('*');
        let (first, second) = (r.option(), r.option());
        let keys: Vec<String> = r.arg().split(',').map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
        for key in &keys {
            if key == "*" { self.cite_all = true; } else if !self.cited.contains(key) { self.cited.push(key.clone()); }
        }
        if word == "nocite" { return; }
        let (before, after) = match (first, second) { (Some(a), Some(b)) => (a, b), (Some(a), None) => (String::new(), a), _ => Default::default() };
        let list: Vec<String> = keys.iter().map(|k| match self.numbers.get(k) {
            Some(n) => format!("<a href=\"#{}\">{n}</a>", encode(&format!("tex-cite:{k}"))),
            None => format!("<span class=\"tex-missing\" title=\"There is no reference {0}\">{0}?</span>", esc(k)),
        }).collect();
        let (before, after) = (self.inline(&before, line), self.inline(&after, line));
        if ["citet", "Citet", "textcite", "Textcite", "citeauthor", "Citeauthor"].contains(&word) {
            let named: Vec<String> = keys.iter().zip(&list).map(|(k, n)| match self.people.get(k).filter(|p| !p.is_empty()) {
                Some(p) if word.ends_with("author") => p.clone(),
                Some(p) => format!("{p} [{n}{}{after}]", if after.is_empty() { "" } else { ", " }),
                None => format!("[{n}]"),
            }).collect();
            f.text(&named.join(", "), line);
            return;
        }
        let html = format!("[{}{}{}{}{}]", before, if before.is_empty() { "" } else { " " }, list.join(", "), if after.is_empty() { "" } else { ", " }, after);
        if word.to_lowercase().starts_with("foot") { self.notes.push(html); let n = self.notes.len(); f.text(&format!("<sup><a name=\"tex-mark-{n}-\"></a><a href=\"#tex-note-{n}-\">{n}</a></sup>"), line); } else { f.text(&html, line); }
    }

    fn bibliography(&mut self, f: &mut Flow) {
        let (mut entries, mut missing) = (Vec::new(), Vec::new());
        for file in std::mem::take(&mut self.bib_files) {
            match (self.files.text)(&file) {
                Some(text) => { let bib = bibtex::parse(&text); self.render(&bib.preamble, 1, false); entries.extend(bib.entries); }
                None => missing.push(file),
            }
        }
        let mut used: Vec<Entry> = self.cited.iter().filter_map(|k| entries.iter().find(|e| e.key == *k)).map(|e| bibtex::with_parent(e, &entries)).collect();
        if self.cite_all { for e in &entries { if !used.iter().any(|u| u.key == e.key) { used.push(bibtex::with_parent(e, &entries)); } } }
        // Most styles sort by the names; these keep the order of the text.
        if !["", "unsrt", "unsrtnat", "ieeetr", "IEEEtran"].contains(&self.bib_style.trim()) { used.sort_by_key(|e| (e.sort_name(), e.get("year").unwrap_or_default().to_string())); }
        let mut items = String::new();
        for (i, e) in used.iter().enumerate() {
            self.new_numbers.insert(e.key.clone(), (i + 1).to_string());
            let names = self.inline(&bibtex::short_names(e), 0);
            self.new_people.insert(e.key.clone(), names);
            items.push_str(&format!("<li><a name=\"tex-cite:{}\"></a>{}</li>", esc(&e.key), self.reference(e)));
        }
        for file in missing { f.block(&format!("<p class=\"tex-missing\">The file {} was not found</p>", esc(&file))); }
        if !items.is_empty() { f.block(&format!("<h2>{}</h2><ol class=\"tex-refs\">{items}</ol>", if self.chapters { "Bibliography" } else { "References" })); }
    }

    fn reference(&mut self, e: &Entry) -> String {
        let field = |tex: &mut Self, name: &str| e.get(name).map(|v| tex.inline(v, 0)).filter(|v| !v.is_empty());
        let mut parts = Vec::new();
        let people = |tex: &mut Self, name: &str| e.get(name).map(|v| bibtex::names(v)).filter(|v| !v.is_empty()).map(|v| tex.inline(&v, 0));
        if let Some(a) = people(self, "author") { parts.push(a); } else if let Some(a) = people(self, "editor") { parts.push(format!("{a} (ed.)")); }
        if let Some(t) = field(self, "title") { parts.push(if ["book", "phdthesis", "mastersthesis", "proceedings", "manual", "booklet"].contains(&&*e.kind) { format!("<i>{t}</i>") } else { t }); }
        let place = field(self, "journal").or_else(|| field(self, "journaltitle")).or_else(|| field(self, "booktitle").map(|b| format!("In {b}")));
        if let Some(mut p) = place.map(|p| format!("<i>{p}</i>")) {
            if let Some(v) = field(self, "volume") { p += &format!(", {v}"); }
            if let Some(n) = field(self, "number") { p += &format!("({n})"); }
            if let Some(n) = field(self, "pages") { p += &format!(": {n}"); }
            parts.push(p);
        } else if let Some(n) = field(self, "pages") { parts.push(format!("Pages {n}")); }
        for name in ["edition", "series", "school", "institution", "organization", "publisher", "howpublished"] { parts.extend(field(self, name)); }
        let date = [field(self, "month"), field(self, "year").or_else(|| field(self, "date"))].into_iter().flatten().collect::<Vec<_>>().join(" ");
        if !date.is_empty() { parts.push(date); }
        parts.extend(field(self, "note"));
        if let Some(doi) = e.get("doi") { let id = doi.trim().trim_start_matches("https://doi.org/"); parts.push(link(&format!("https://doi.org/{id}"), &format!("doi:{}", esc(id)))); }
        if let Some(url) = e.get("url") { let url = url.trim().replace("\\_", "_").replace("\\%", "%"); parts.push(link(&url, &esc(&url))); }
        parts.iter().map(|p| if p.ends_with(['.', '?', '!']) { p.clone() } else { format!("{p}.") }).collect::<Vec<_>>().join(" ")
    }

    // ---- Environments ----

    /// The source up to the `\end` of this environment.
    fn body(&mut self, name: &str, r: &mut Reader) -> String {
        if VERBATIM.contains(&name) { return r.until(&format!("\\end{{{name}}}")); }
        let (mut out, mut open) = (String::new(), 1);
        while let Some(c) = r.next() {
            if c == '%' { while r.next().is_some_and(|c| c != '\n') {} out.push_str("%\n"); continue; }
            if c != '\\' { out.push(c); continue; }
            let word = r.word();
            if word == "begin" || word == "end" {
                let inner = r.arg();
                let inner = inner.trim();
                if word == "end" && inner == name { open -= 1; if open == 0 { return out; } }
                if word == "begin" && inner == name { open += 1; }
                out.push_str(&format!("\\{word}{{{inner}}}"));
                if word == "begin" && VERBATIM.contains(&inner) { out.push_str(&r.until(&format!("\\end{{{inner}}}"))); out.push_str(&format!("\\end{{{inner}}}")); }
                continue;
            }
            // "\be" and "\ee" for the begin and end of an equation.
            if let Some(m) = self.macros.get(&word).filter(|m| m.args == 0 && (m.body.contains("\\begin{") || m.body.contains("\\end{"))).cloned() {
                let text = self.expand(&m, r);
                r.push(&text);
                continue;
            }
            out.push('\\');
            out.push_str(&word);
        }
        out
    }

    fn environment(&mut self, name: &str, r: &mut Reader, f: &mut Flow, line: usize) {
        if let Some((m, end)) = self.environments.get(name).cloned() {
            let start = self.expand(&m, r);
            let body = self.body(name, r);
            // A group of its own, like in TeX.
            r.push(&format!("{{{start} {body}{end}}}"));
            return;
        }
        let base = name.trim_end_matches('*');
        if ["tabular", "tabularx", "tabulary", "tabular*", "longtable", "longtable*", "array", "tblr", "supertabular", "xltabular"].contains(&name) {
            if ["tabularx", "tabulary", "tabular*", "xltabular"].contains(&name) { r.arg(); }
            r.option();
            let spec = r.arg();
            let at = r.line;
            let body = self.body(name, r);
            let html = self.table(&spec, &body, at);
            if name.starts_with("longtable") { f.block(&html); } else { f.text(&html, line); }
            return;
        }
        if MATH.contains(&name) {
            let body = self.body(name, r);
            if name == "math" { let html = self.formula(&body, false); f.text(&html, line); } else { self.display(&body, Some(name), f, line); }
            return;
        }
        if VERBATIM.contains(&name) {
            let o = if name.starts_with("filecontents") { None } else { r.option() };
            let language = if name == "minted" { r.arg() } else { o.map(|o| options(&o).get("language").cloned().unwrap_or_default()).unwrap_or_default() };
            let body = self.body(name, r);
            let body = body.strip_prefix('\n').unwrap_or(&body).trim_end();
            if name != "comment" && !name.starts_with("filecontents") { f.block(&format!("<div data-line=\"{line}\">{}</div>\n", highlight_code(body, &language.trim().to_lowercase()))); }
            return;
        }
        if DRAWINGS.contains(&name) {
            self.body(name, r);
            f.block(&format!("<p class=\"tex-drawing\" data-line=\"{line}\">✏ A drawing made with <code>{}</code>. The PDF shows it.</p>\n", esc(name)));
            return;
        }
        if let Some(t) = self.theorems.get(name).cloned() {
            let extra = r.option();
            let at = r.line;
            let body = self.body(name, r);
            let title = self.inline(&t.title, line);
            let number = match &t.counter { Some(c) => { self.step(c); let n = self.the(c); self.current = (n.clone(), plain(&title)); format!(" {n}") } None => String::new() };
            let extra = extra.map(|e| format!(" ({})", self.inline(&e, line))).unwrap_or_default();
            let html = self.render(&body, at, true);
            f.block(&format!("<div class=\"tex-theorem\">{}</div>\n", run_in(&format!("<b>{title}{number}</b>{extra}<b>.</b>"), &html)));
            return;
        }
        match base {
            "document" => {
                let at = r.line;
                let body = self.body(name, r);
                self.unknown.clear();
                let html = self.render(&body, at, true);
                self.body = Some(html);
            }
            "itemize" | "enumerate" | "description" | "compactitem" | "compactenum" | "inparaenum" | "trivlist" | "list" => self.list(name, r, f),
            "figure" | "table" | "wrapfigure" | "wraptable" | "SCfigure" | "sidewaysfigure" | "sidewaystable" | "algorithm" | "listing" => {
                r.option();
                if base.starts_with("wrap") { r.arg(); r.option(); r.arg(); }
                let at = r.line;
                let body = self.body(name, r);
                let old = std::mem::replace(&mut self.float, if base.contains("table") { "Table" } else if base == "algorithm" { "Algorithm" } else if base == "listing" { "Listing" } else { "Figure" });
                for c in ["subfigure", "subtable"] { self.counters.insert(c.into(), 0); }
                // So that references to parts of it know its number.
                let html = self.render(&body, at, true);
                self.float = old;
                f.block(&format!("<figure class=\"tex-float\" data-line=\"{line}\">{html}</figure>\n"));
            }
            "subfigure" | "subtable" => { r.option(); r.arg(); let body = self.body(name, r); self.sub_float(&body, f, line); }
            "tabbing" => { let body = self.body(name, r).replace("\\=", " ").replace("\\>", "\u{2003}").replace("\\kill", ""); let html = self.render(&body, line, true); f.block(&html); }
            "thebibliography" => {
                r.arg();
                let at = r.line;
                let body = self.body(name, r);
                let mut items = String::new();
                for (mark, text, at) in split_top(&body, at, &mut |p| p == "\\bibitem") {
                    if mark.is_empty() { continue; }
                    let mut item = Reader::new(&text, at);
                    let label = item.option();
                    let key = item.arg();
                    let n = self.new_numbers.len() + 1;
                    let shown = label.map_or(n.to_string(), |l| self.inline(&l, at));
                    self.new_numbers.insert(key.trim().into(), shown.clone());
                    let rest: String = item.rest().iter().collect();
                    items.push_str(&format!("<li data-line=\"{at}\"><a name=\"tex-cite:{}\"></a>[{shown}] {}</li>", esc(key.trim()), self.inline(&rest, at)));
                }
                f.block(&format!("<h2>{}</h2><ul class=\"tex-refs tex-own\">{items}</ul>\n", if self.chapters { "Bibliography" } else { "References" }));
            }
            _ => {
                let mut head = String::new();
                match base {
                    "minipage" => { r.option(); r.option(); r.option(); r.arg(); }
                    "multicols" | "column" | "adjustwidth" | "adjustbox" | "spacing" | "textblock" => { r.option(); r.arg(); if base == "adjustwidth" { r.arg(); } r.option(); }
                    "block" | "alertblock" | "exampleblock" => { let t = r.arg(); head = format!("<b>{}</b>", self.inline(&t, line)); }
                    "frame" => { r.option(); if r.peek() == Some('{') { let t = r.arg(); head = format!("<h3>{}</h3>", self.inline(&t, line)); } }
                    "proof" => { let t = r.option(); head = format!("<i>{}.</i>", t.map_or("Proof".into(), |t| self.inline(&t, line))); }
                    _ => { r.option(); }
                }
                let at = r.line;
                let body = self.body(name, r);
                let style = SWITCHED.iter().find(|(n, ..)| *n == base).map(|(n, ..)| *n);
                let body = match style { Some(s) => format!("\\{s} {body}"), None => body };
                let html = self.render(&body, at, true);
                f.block(&match base {
                    "abstract" => format!("<section class=\"tex-abstract\"><b>Abstract</b>{html}</section>\n"),
                    "quote" | "quotation" | "displayquote" | "verse" => format!("<blockquote>{html}</blockquote>\n"),
                    "center" => format!("<div class=\"tex-center\">{html}</div>\n"),
                    "flushright" => format!("<div style=\"text-align:right\">{html}</div>\n"),
                    "proof" => format!("<div class=\"tex-proof\">{}<span class=\"tex-qed\">∎</span></div>\n", run_in(&head, &html)),
                    "frame" => format!("<section class=\"tex-frame\" data-line=\"{line}\">{head}{html}</section>\n"),
                    "block" | "alertblock" | "exampleblock" => format!("<div class=\"tex-theorem\">{head}{html}</div>\n"),
                    "minipage" => format!("<div class=\"tex-mini\">{html}</div>\n"),
                    _ => html,
                });
            }
        }
    }

    fn sub_float(&mut self, body: &str, f: &mut Flow, line: usize) {
        let whole = self.float;
        self.float = if whole == "Table" { "subtable" } else { "subfigure" };
        let counter = self.float;
        self.step(counter);
        // The caption of the whole comes later, and has the next number.
        let old = self.counters.get(&whole.to_lowercase()).copied().unwrap_or(0);
        self.counters.insert(whole.to_lowercase(), old + 1);
        let n = format!("{}{}", self.the(&whole.to_lowercase()), counted("alph", self.counters[counter]));
        self.counters.insert(whole.to_lowercase(), old);
        self.current = (n, whole.into());
        let html = self.render(body, line, true);
        self.float = whole;
        f.block(&format!("<figure class=\"tex-sub\">{html}</figure>"));
    }

    fn list(&mut self, kind: &str, r: &mut Reader, f: &mut Flow) {
        let o = options(&r.option().unwrap_or_default());
        if kind == "list" { r.arg(); r.arg(); }
        let at = r.line;
        let body = self.body(kind, r);
        let ordered = kind.contains("enum");
        // `[label=(\alph*)]`, or the short `[(a)]` of the package enumerate.
        let label = o.get("label").cloned().or_else(|| o.iter().find(|(k, v)| ordered && v.is_empty() && !k.is_empty() && !["noitemsep", "nosep", "resume"].contains(&k.as_str()) && k.len() < 12).map(|(k, _)| ["a", "A", "i", "I", "1"].iter().zip(["\\alph*", "\\Alph*", "\\roman*", "\\Roman*", "\\arabic*"]).find(|(c, _)| k.contains(**c)).map_or(k.clone(), |(c, s)| k.replacen(c, s, 1))));
        let start: i64 = o.get("start").and_then(|s| s.parse().ok()).unwrap_or(1);
        self.list_depth += 1;
        let counter = format!("enum{}", roman(self.list_depth as i64));
        self.counters.insert(counter.clone(), start - 1);
        let mut items = String::new();
        for (i, (mark, text, at)) in split_top(&body, at, &mut |p| p == "\\item").into_iter().enumerate() {
            if i == 0 && mark.is_empty() { self.render(&text, at, false); continue; } // lengths and the like
            let mut item = Reader::new(&text, at);
            let own = item.option();
            let from = item.line;
            let rest: String = item.rest().iter().collect();
            if ordered && own.is_none() {
                *self.counters.get_mut(&counter).unwrap() += 1;
                let n = self.counters[&counter];
                self.current = (counted(["arabic", "alph", "roman", "Alph"][(self.list_depth - 1) % 4], n), "Item".into());
            }
            let n = self.counters[&counter];
            let shown = own.map(|o| self.inline(&o, at)).or_else(|| label.as_ref().map(|l| {
                let l = ["arabic", "alph", "Alph", "roman", "Roman"].iter().fold(l.clone(), |l, s| l.replace(&format!("\\{s}*"), &counted(s, n)));
                let html = self.inline(&l, at);
                if ordered { self.current = (plain(&html).trim().to_string(), "Item".into()); }
                html
            }));
            let html = self.render(rest.trim_start(), from, false);
            items.push_str(&match (kind, shown) {
                ("description" | "description*", s) => format!("<dt data-line=\"{at}\">{}</dt><dd>{html}</dd>", s.unwrap_or_default()),
                (_, Some(s)) => {
                    let mark = format!("<span class=\"tex-mark\">{s}</span>");
                    format!("<li class=\"tex-marked\" data-line=\"{at}\">{}</li>", if html.starts_with("<p ") { run_in(&mark, &html) } else { format!("{mark} {html}") })
                }
                _ => format!("<li data-line=\"{at}\">{html}</li>"),
            });
        }
        self.list_depth -= 1;
        let tag = if ordered { "ol" } else if kind.starts_with("description") { "dl" } else { "ul" };
        let first = if ordered && start != 1 { format!(" start=\"{start}\"") } else { String::new() };
        f.block(&format!("<{tag}{first}>{items}</{tag}>\n"));
    }

    fn table(&mut self, spec: &str, body: &str, line: usize) -> String {
        // The places of the columns: "l|c|p{3cm}*{2}{r}".
        let mut places = Vec::new();
        let mut s = Reader::new(spec, 0);
        while let Some(c) = s.next() {
            match c {
                'l' | 'X' | 'L' | 'J' => places.push(""),
                'c' | 'C' => places.push("center"),
                'r' | 'R' | 'S' => places.push("right"),
                'p' | 'm' | 'b' => { s.arg(); places.push(""); }
                '@' | '!' | '>' | '<' => { s.arg(); }
                '*' => { let (n, what) = (s.arg().parse::<usize>().unwrap_or(1).min(50), s.arg()); if places.len() < 200 { s.push(&what.repeat(n)); } }
                _ => {}
            }
        }
        let mut rows: Vec<Vec<(String, usize)>> = vec![vec![(String::new(), line)]];
        for (mark, text, at) in split_top(body, line, &mut |p| ["&", "\\\\", "\\tabularnewline"].contains(&p)) {
            match mark.as_str() {
                "" => rows[0][0] = (text, at),
                "&" => rows.last_mut().unwrap().push((text, at)),
                // "\\[2pt]" and "\\*"
                _ => { let mut t = Reader::new(&text, at); t.eat('*'); t.option(); let rest = t.rest().iter().collect(); rows.push(vec![(rest, at)]); }
            }
        }
        let (mut out, mut heads, mut lines) = (Vec::<String>::new(), 0, 0);
        let mut first_head = 0;
        // Column → rows still covered by a cell from above.
        let mut covered: HashMap<usize, usize> = HashMap::new();
        for row in rows {
            let start = row[0].0.trim_start();
            if start.contains("\\midrule") && heads == 0 { heads = out.len(); }
            if start.contains("\\hline") { lines += 1; if lines == 2 && out.len() == 1 && heads == 0 { heads = 1; } }
            // A long table repeats its head on every page.
            if start.contains("\\endfirsthead") { first_head = out.len(); heads = first_head; }
            else if start.contains("\\endhead") { if first_head > 0 { out.truncate(first_head); } else { heads = out.len(); first_head = heads; } }
            if start.contains("\\endfoot") || start.contains("\\endlastfoot") { out.truncate(first_head); }
            let (mut cells, mut column, mut empty) = (String::new(), 0, true);
            let single = row.len() == 1;
            for (text, at) in row {
                let mut span = (1, 1);
                let mut place = places.get(column).copied().unwrap_or("");
                let mut text = text;
                for _ in 0..2 {
                    let trimmed = strip_rules(&text);
                    if let Some(rest) = trimmed.strip_prefix("\\multicolumn") {
                        let mut m = Reader::new(rest, at);
                        span.0 = m.arg().trim().parse().unwrap_or(1).clamp(1, 100);
                        place = match m.arg().chars().find(|c| "lcrp".contains(*c)) { Some('c') => "center", Some('r') => "right", _ => "" };
                        text = m.arg();
                    } else if let Some(rest) = trimmed.strip_prefix("\\multirow") {
                        let mut m = Reader::new(rest, at);
                        m.option();
                        span.1 = m.arg().trim().parse::<i64>().unwrap_or(1).clamp(1, 1000) as usize;
                        m.option();
                        m.arg();
                        m.option();
                        text = m.arg();
                    }
                }
                let html = self.render(&text, at, false);
                let html = html.trim();
                empty &= html.is_empty();
                let hidden = covered.get_mut(&column).filter(|n| **n > 0).map(|n| *n -= 1).is_some();
                if !(hidden && html.is_empty()) {
                    let style = if place.is_empty() { String::new() } else { format!(" style=\"text-align:{place}\"") };
                    let mut attributes = String::new();
                    if span.0 > 1 { attributes += &format!(" colspan=\"{}\"", span.0); }
                    if span.1 > 1 { attributes += &format!(" rowspan=\"{}\"", span.1); for c in column..column + span.0 { covered.insert(c, span.1 - 1); } }
                    cells.push_str(&format!("<td{attributes}{style}>{html}</td>"));
                }
                column += span.0;
            }
            if !(single && empty) { out.push(cells); }
        }
        let rows: String = out.into_iter().enumerate().map(|(i, cells)| format!("<tr>{}</tr>", if i < heads { cells.replace("<td", "<th").replace("</td>", "</th>") } else { cells })).collect();
        format!("<table data-line=\"{line}\">{rows}</table>")
    }
}

/// Without the lines above a row.
fn strip_rules(text: &str) -> &str {
    let mut text = text.trim_start();
    'again: loop {
        for rule in ["%\n", "\\hline", "\\toprule", "\\midrule", "\\bottomrule", "\\endhead", "\\endfirsthead", "\\endfoot", "\\endlastfoot", "\\centering"] {
            if let Some(rest) = text.strip_prefix(rule) { text = rest.trim_start(); continue 'again; }
        }
        for rule in ["\\cline", "\\cmidrule", "\\rowcolor"] {
            if let Some(end) = text.strip_prefix(rule).and_then(|r| r.find('}')) { text = text[rule.len() + end + 1..].trim_start(); continue 'again; }
        }
        return text;
    }
}

fn html_without_links(html: &str) -> String {
    let mut out = String::new();
    for (i, part) in html.split("<a ").enumerate() { if i == 0 { out.push_str(part); } else { out.push_str(part.split_once('>').map_or("", |(_, rest)| rest)); } }
    out.replace("</a>", "")
}

/// A link, unless it is of a kind that could run something.
fn link(url: &str, text: &str) -> String {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).filter(|s| !s.contains(['/', '#', '?']));
    if scheme.is_some_and(|s| !["http", "https", "mailto", "ftp"].contains(&&*s)) { return text.to_string(); }
    format!("<a href=\"{}\">{text}</a>", esc(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(source: &str) -> String {
        to_html(source, &Files {
            picture: &|n| (n == "img/a.png").then(|| "data:image/png;base64,AA".into()),
            text: &|n| match n {
                "part.tex" => Some("Text of the \\my{part}.".into()),
                "loop.tex" => Some("x\\input{loop}".into()),
                "refs.bib" => Some("@article{b, author={Zed, Ana}, title={On {TeX} \\& more}, journal=J, year=2001}\n@book{a, author={Abel, B.}, title={Book}, year=1999}\n@misc{unused, title={No}}".into()),
                _ => None,
            },
        }).unwrap_or_default()
    }
    fn doc(body: &str) -> String { page(&format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\nafter")) }
    /// The formulas, as KaTeX gets them.
    fn math(html: &str) -> Vec<String> { html.split("data-tex=\"").skip(1).map(|p| crate::percent_decode(p.split('"').next().unwrap())).collect() }
    #[track_caller]
    fn has(html: &str, parts: &[&str]) { for p in parts { assert!(html.contains(p), "no {p:?} in\n{html}"); } }

    #[test]
    fn text() {
        let h = doc("``A'' --- it's 1--2, \\'e \\~n \\\"{o} \\c{c} \\ss{} \\LaTeX\\ is 5\\% \\& <b>.% note\n\n\\textbf{bold \\emph{both}} {\\bf old} \\texttt{x_1} a~b \\verb|\\x{<|");
        has(&h, &["“A” — it’s 1–2, é ñ ö ç ß", "</span> is 5% &amp; &lt;b&gt;.", "<b>bold <em>both</em></b> <b>old</b> <code>x_1</code> a\u{a0}b", "<code>\\x{&lt;</code>"]);
        assert!(!h.contains("note") && !h.contains("after"));
    }

    #[test]
    fn structure() {
        let h = page("\\documentclass{article}\n\\title{T}\\author{A \\and B}\\date{2020}\n\\begin{document}\\maketitle\n\\tableofcontents\n\\section{One}\\label{s}\nSee \\ref{later} and \\ref{no}.\n\\subsection{Two}\n\\section*{Free}\n\\section{Three}\\label{later}\nIn \\ref{s}, \\autoref{s}.\\footnote{Note.}\n\\appendix\\section{More}\\end{document}");
        has(&h, &["<h1>T</h1>", "<span>A</span><span>B</span>", "<span class=\"tex-number\">1.1</span> Two", "<a href=\"#tex%3Alater\">2</a>", "title=\"There is no label no\"", "Section 1</a>", "</a>Free</h2>", "A</span> More", "<a name=\"tex-note-1-\"></a>Note."]);
    }

    #[test]
    fn lists_and_tables() {
        let h = doc("\\begin{itemize}\\item one\\item[x] two\\begin{enumerate}[label=(\\alph*)]\\item in\\end{enumerate}\\end{itemize}\\begin{description}\\item[K] v\\end{description}\n\\begin{table}\\begin{tabular}{l|r}\\toprule A & B\\\\ \\midrule \\multicolumn{2}{c}{wide}\\\\ \\hline 1 \\& 2 & 3\\\\[2pt] \\bottomrule\\end{tabular}\\caption{Cap}\\label{t}\\end{table} \\ref{t}");
        has(&h, &["one</li>", "<span class=\"tex-mark\">x</span> two", "<span class=\"tex-mark\">(a)</span> in", "<dt data-line=\"3\">K</dt><dd>v</dd>", "<th>A</th><th style=\"text-align:right\">B</th>", "<td colspan=\"2\" style=\"text-align:center\">wide</td>", "<td>1 &amp; 2</td>", "<b>Table 1:</b> Cap", "\">1</a>"]);
        assert_eq!(h.matches("<tr>").count(), 3);
    }

    #[test]
    fn formulas() {
        let h = page("\\newcommand{\\ip}[2]{\\langle #1,#2\\rangle}\\DeclareMathOperator{\\tr}{tr}\\def\\R{\\mathbb R}\n\\let\\old\\vec\\renewcommand{\\vec}[1]{\\old{\\mathbf{#1}}}\n\\begin{document}$\\ip{a}{b}<1$ \\(\\R x\\) $\\vec x$ $\\tr A$\n\\begin{align}a&=b\\label{e}\\\\c&=d\\nonumber\\\\e&=f\\end{align}\\begin{equation*}z\\end{equation*}\\eqref{e}\\[\\begin{matrix}1\\\\2\\end{matrix}\\]\\end{document}");
        let m = math(&h);
        assert_eq!(m[0], "\\langle a,b\\rangle<1");
        assert_eq!(m[1], "\\mathbb R x");
        assert_eq!(m[2], "\\vec{\\mathbf{x}}");
        assert_eq!(m[3], "\\operatorname{tr} A");
        assert_eq!(m[4], "\\begin{align*}a&=b \\tag{1} \\\\ c&=d \\\\ e&=f \\tag{2}\\end{align*}");
        assert_eq!(m[5], "z");
        assert_eq!(m[6], "\\begin{matrix}1\\\\2\\end{matrix}");
        has(&h, &["<a href=\"#tex%3Ae\">(1)</a>"]);
    }

    #[test]
    fn own_commands_and_files() {
        let h = page("\\documentclass{article}\\newcommand{\\my}[2][d]{<#1:#2>}\\newenvironment{note}{\\textbf{N}: }{!}\\newif\\ifa\\atrue\n\\newtheorem{thm}{Theorem}[section]\\begin{document}\\section{S}\\my{a} \\my[b]{c} \\begin{note}hi\\end{note} \\ifa yes\\else no\\fi \\iffalse gone\\fi\n\\begin{thm}[Abel]\\label{th}Text.\\end{thm}\\begin{proof}P\\end{proof}\\ref{th} \\input{part} \\input{none} \\odd{x}\\includegraphics[width=.5\\textwidth]{img/a}\\includegraphics{b.pdf}\\end{document}");
        has(&h, &["&lt;d:a&gt; &lt;b:c&gt;", "<b>N</b>: hi!", "yes", "<b>Theorem 1.1</b> (Abel)<b>.</b> <a name=\"tex:th\"></a>Text.", "<i>Proof.</i> P", "Text of the &lt;d:part&gt;.", "The file none was not found", "<code>\\odd</code>", "style=\"width:50%\"", "🖼 b.pdf"]);
        assert!(!h.contains("gone") && !h.contains(">no<"));
    }

    #[test]
    fn references() {
        let h = doc("\\cite{b}, \\citep[see][p. 3]{a,zz}\\bibliographystyle{plain}\\bibliography{refs}");
        has(&h, &["[<a href=\"#tex-cite%3Ab\">2</a>]", "[see <a href=\"#tex-cite%3Aa\">1</a>, <span class=\"tex-missing\" title=\"There is no reference zz\">zz?</span>, p. 3]", "Ana Zed. On TeX &amp; more. <i>J</i>. 2001."]);
        has(&doc("\\citet[p. 1]{b}, \\citeauthor{a}\\bibliography{refs}"), &["Zed [<a href=\"#tex-cite%3Ab\">1</a>, p. 1], Abel"]);
        assert!(!h.contains("No."));
        let b = bibliography_to_html("@article{k, title={T}}\n@article{K, title={U}}", &Files { picture: &|_| None, text: &|_| None });
        has(&b, &["2 references", "data-line=\"2\"", "used twice"]);
    }

    #[test]
    fn code_and_lines() {
        let h = doc("One.\n\n\\begin{verbatim}\n\\section{no} % kept\n\\end{verbatim}\n\\begin{lstlisting}[language=Python]\nif a < 1: pass\n\\end{lstlisting}\n\nLast.");
        has(&h, &["<p data-line=\"3\">One.</p>", "\\section{no} % kept", "<p data-line=\"12\">Last.</p>"]);
        assert!(!h.contains("tex-part"));
    }

    #[test]
    fn hostile_input() {
        let h = doc("\\href{javascript:alert(1)}{x} \\url{https://a.b/?q=\"><script>} \\label{\"><script>}\\ref{\"><script>} \\includegraphics{\"><script>}\\begin{\"><script>}y\\end{\"><script>}");
        assert!(!h.contains("<script") && !h.contains("javascript:"), "{h}");
        // Without end, or not closed.
        for source in ["\\def\\a{\\a\\a}\\a x", "\\newcommand{\\a}[1]{\\a{#1#1}}\\a{xy}$\\a z$", "\\input{loop}", "\\begin{itemize}\\item \\begin{tabular}{*{99}{*{99}{c}}} {{{ $x", "\\begin{a}\\begin{b}\\end{a}", "\\", "$$", "\\newcommand", "\\begin{tikzpicture}", "é\\é{ñ}\\'"] {
            let start = std::time::Instant::now();
            page(source);
            assert!(start.elapsed().as_secs() < 5, "{source}");
        }
        let deep = "{\\bf ".repeat(5000) + &"\\begin{quote}".repeat(3000) + "x" + &"\\end{quote}".repeat(3000);
        page(&deep);
        assert!(!page("\\documentclass{article}\\begin{document}\n\\end{document}").is_empty());
        assert!(to_html("\\newcommand{\\x}{y}\n% only this", &Files { picture: &|_| None, text: &|_| None }).is_none());
    }
}
