//! The written text of a document, apart from its code, addresses, properties
//! and markup: words, sentences, language and reading ease.

use once_cell::sync::Lazy;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

/// Around inline code in the text of a block: shown, but not counted as prose.
const CODE: [char; 2] = ['\u{1}', '\u{2}'];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format { Markdown, Plain, Html, Code }

impl Format {
    /// How to read a file; a new note without a name is Markdown.
    pub fn of(path: &str) -> Format {
        let ext = path.rsplit(['/', '\\']).next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_lowercase());
        match ext.as_deref() {
            Some("md" | "markdown" | "mdown" | "mkd" | "mdx" | "qmd" | "rmd") => Format::Markdown,
            None if path.is_empty() => Format::Markdown,
            None | Some("txt" | "text" | "log" | "rst" | "adoc" | "asciidoc" | "org" | "tex" | "wiki" | "wikitext" | "mediawiki" | "mw") => Format::Plain,
            Some("html" | "htm" | "xhtml") => Format::Html,
            _ => Format::Code,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Heading(u8), Text, Cell }

#[derive(Debug)]
pub struct Block { pub kind: Kind, /** From 1. */ pub line: usize, text: String }

impl Block {
    /// The text as it reads, with its code.
    pub fn shown(&self) -> String { shown(&self.text) }
    pub fn words(&self) -> Vec<&str> { words(&self.text) }
    pub fn sentences(&self) -> Vec<&str> { sentences(&self.text) }
}

pub fn shown(text: &str) -> String { text.replace(CODE, "").split_whitespace().collect::<Vec<_>>().join(" ") }

#[derive(Debug)]
pub struct Link { pub target: String, pub line: usize, pub wiki: bool }

#[derive(Default, Debug)]
pub struct Parts { pub blocks: Vec<Block>, pub code_words: usize, pub links: Vec<Link>, pub properties: bool }

impl Parts {
    pub fn word_count(&self) -> usize { self.blocks.iter().map(|b| b.words().len()).sum() }
    /// Lower case, block by block.
    pub fn all_words(&self) -> Vec<String> { self.blocks.iter().flat_map(|b| b.words()).map(normal).collect() }
}

pub fn normal(word: &str) -> String { word.to_lowercase().replace('’', "'") }

pub fn read(text: &str, format: Format) -> Parts {
    match format {
        Format::Markdown => read_markdown(text),
        Format::Plain => read_plain(text),
        Format::Html => read_plain(&without_tags(text)),
        Format::Code => Parts { code_words: text.split_whitespace().count(), ..Parts::default() },
    }
}

fn read_plain(text: &str) -> Parts {
    let mut parts = Parts::default();
    let mut open: Option<Block> = None;
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() { parts.blocks.extend(open.take()); continue; }
        let block = open.get_or_insert_with(|| Block { kind: Kind::Text, line: i + 1, text: String::new() });
        block.text.push_str(line.trim());
        block.text.push(' ');
    }
    parts.blocks.extend(open);
    parts
}

/// The text of a page; line breaks stay, so line numbers do too.
fn without_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let keep_lines = |s: &str, out: &mut String| out.extend(s.chars().filter(|c| *c == '\n'));
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name: String = rest[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '!' | '-')).collect::<String>().to_ascii_lowercase();
        let end = match name.as_str() {
            "script" | "style" => {
                let close = format!("</{name}");
                // Positions in the lower case copy are the same: only ASCII changes.
                rest.to_ascii_lowercase().find(&close).and_then(|i| rest[i..].find('>').map(|e| i + e + 1))
            }
            n if n.starts_with("!--") => rest.find("-->").map(|i| i + 3),
            "" => { out.push('<'); rest = &rest[1..]; continue; }
            _ => rest.find('>').map(|i| i + 1),
        }.unwrap_or(rest.len());
        keep_lines(&rest[..end], &mut out);
        let inline = ["a", "b", "i", "em", "strong", "span", "code", "u", "s", "small", "sub", "sup", "mark", "abbr", "font"];
        if !inline.contains(&name.trim_start_matches('/')) { out.push('\n'); }
        rest = &rest[end..];
    }
    out.push_str(rest);
    for (entity, c) in [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] { out = out.replace(entity, c); }
    out
}

fn read_markdown(text: &str) -> Parts {
    let options = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH | Options::ENABLE_WIKILINKS | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut parts = Parts::default();
    let mut open: Option<Block> = None;
    let (mut seen, mut line) = (0, 1); // the line of the byte `seen`
    let (mut in_code, mut in_data) = (false, false);
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        if range.start > seen {
            line += memchr::memchr_iter(b'\n', &text.as_bytes()[seen..range.start]).count();
            seen = range.start;
        }
        // An end event starts where its block does, so it can be behind `seen`.
        let add = |s: &str, open: &mut Option<Block>| open.get_or_insert_with(|| Block { kind: Kind::Text, line, text: String::new() }).text.push_str(s);
        match event {
            Event::Text(t) if in_code => parts.code_words += t.split_whitespace().count(),
            Event::Text(_) if in_data => {}
            Event::Text(t) => add(&t, &mut open),
            Event::Code(t) => {
                parts.code_words += t.split_whitespace().count();
                add(&format!("{}{}{}", CODE[0], t.replace(CODE, ""), CODE[1]), &mut open);
            }
            Event::SoftBreak | Event::HardBreak => add(" ", &mut open),
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) | Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image) => {}
            Event::Start(Tag::Link { link_type, dest_url, .. } | Tag::Image { link_type, dest_url, .. }) => {
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                parts.links.push(Link { target: dest_url.trim_end_matches('\\').to_string(), line, wiki });
            }
            Event::Start(tag) => {
                parts.blocks.extend(open.take());
                match tag {
                    Tag::CodeBlock(_) => in_code = true,
                    Tag::MetadataBlock(_) => { in_data = true; parts.properties = true; }
                    Tag::Heading { level, .. } => open = Some(Block { kind: Kind::Heading(level as u8), line, text: String::new() }),
                    Tag::TableCell => open = Some(Block { kind: Kind::Cell, line, text: String::new() }),
                    _ => {}
                }
            }
            Event::End(tag) => {
                parts.blocks.extend(open.take());
                match tag {
                    TagEnd::CodeBlock => in_code = false,
                    TagEnd::MetadataBlock(_) => in_data = false,
                    _ => {}
                }
            }
            _ => {} // HTML, math, rules
        }
    }
    parts.blocks.extend(open);
    for b in &mut parts.blocks {
        // The name of a callout: `[!note]`.
        if let Some(rest) = b.text.strip_prefix("[!").and_then(|r| r.split_once(']')) { b.text = rest.1.trim_start_matches(['+', '-']).to_string(); }
    }
    parts.blocks.retain(|b| !b.text.trim().is_empty() || matches!(b.kind, Kind::Heading(_)));
    parts
}

fn is_word_char(c: char) -> bool { c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c) }

/// The words of a text: no numbers, symbols, code or addresses.
pub fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (i, part) in text.split(CODE).enumerate() {
        if i % 2 == 1 { continue; } // code
        for chunk in part.split_whitespace() {
            if chunk.contains("://") || chunk.starts_with("www.") || (chunk.contains('@') && chunk.contains('.')) { continue; }
            for word in chunk.split(|c: char| !(is_word_char(c) || matches!(c, '\'' | '’' | '-' | '_' | '.' | '+' | '#' | '&'))) {
                let word = word.trim_start_matches(|c| !is_word_char(c)).trim_end_matches(|c| !(is_word_char(c) || matches!(c, '+' | '#')));
                if word.chars().any(char::is_alphabetic) { out.push(word); }
            }
        }
    }
    out
}

const SHORT_FORMS: &[&str] = &[
    "e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "prof", "st", "no", "fig", "approx", "inc", "ltd", "jr",
    "sr", "sra", "srta", "dra", "ud", "uds", "p.ej", "ej", "pág", "págs", "núm", "art", "cap", "aprox", "ing", "lic", "cf", "al",
];

/// A text cut where its sentences end: "0.6.7" and "e.g." do not end one.
pub fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut code) = (0, false);
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if CODE.contains(&c) { code = c == CODE[0]; }
        if code || !matches!(c, '.' | '!' | '?' | '…' | '。' | '！' | '？') { continue; }
        while chars.peek().is_some_and(|(_, n)| matches!(n, '.' | '!' | '?' | '…' | ')' | ']' | '"' | '\'' | '”' | '’' | '»')) { chars.next(); }
        let end = chars.peek().map_or(text.len(), |(j, _)| *j);
        let after = &text[end..];
        let wide = matches!(c, '。' | '！' | '？');
        if !wide && !after.is_empty() && !after.starts_with(char::is_whitespace) { continue; }
        if c == '.' {
            let last = text[start..i].rsplit(|c: char| c.is_whitespace() || c == '(').next().unwrap_or_default().to_lowercase();
            let initial = last.chars().count() == 1 && last.chars().all(char::is_alphabetic) && last != "a" && last != "i" && last != "o" && last != "y";
            let number = i - start < 4 && !last.is_empty() && last.chars().all(|c| c.is_ascii_digit());
            if !after.trim().is_empty() && (initial || number || SHORT_FORMS.contains(&last.as_str()) || after.trim_start().starts_with(char::is_lowercase)) { continue; }
        }
        out.push(&text[start..end]);
        start = end;
    }
    out.push(&text[start..]);
    out.retain(|s| !words(s).is_empty());
    out
}

// ---- Languages ----

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Lang { English, Spanish, French, German, Portuguese, Italian, Unknown }

/// The most common words of each language: they tell it, and say little about a text.
const COMMON: [(Lang, &str); 6] = [
    (Lang::English, "the of and to in a is that for it as was with be by on not he i this are or his from at which but have an had they you were their one all we can her has there been if more when will would who so no she other its may these what them than some him time into only could new then do any my now such like our over me even most made after also did many off must before through years where much your way well down should because each just those people how too little good very make still own see work here get between both under never same another know while last might us upon since against about up out does don't doesn't isn't can't it's during without within again further once being having whose why whether however therefore else yes per via using used use shall cannot itself themselves himself herself am"),
    (Lang::Spanish, "el la de que y en un una los las del se por con no para su al lo como más pero sus le ya o este sí porque esta entre cuando muy sin sobre también me hasta hay donde quien desde todo nos durante todos uno les ni contra otros ese eso ante ellos e esto mí antes algunos qué unos yo otro otras otra él tanto esa estos mucho quienes nada muchos cual poco ella estar estas algunas algo nosotros mi mis tú te ti tu tus ellas es son fue ser era eran está están estaba soy eres somos han ha he hemos haber había tiene tienen tener puede pueden debe deben cada así si solo sólo según mediante aunque mientras luego entonces aquí ahí allí hacer hace bien dos vez parte después además mismo misma mismos mismas cualquier cuál cómo cuándo dónde usted ustedes sea sean fueron sido siendo"),
    (Lang::French, "le la les de des du un une et est en que qui dans pour pas ne sur au aux avec ce cette ces il elle ils elles on nous vous je tu se sa son ses leur leurs plus par mais ou où comme sont été être avoir fait tout tous toute même aussi bien sans sous entre si lui y d'un d'une l'on c'est n'est qu'il après avant quand dont ainsi très peut encore"),
    (Lang::German, "der die das und in den von zu mit sich des auf für ist im dem nicht ein eine als auch es an werden aus er hat dass sie nach wird bei einer um am sind noch wie einem über einen so zum war haben nur oder aber vor zur bis mehr durch man sein wurde wenn ich wir kann eines dieser diese dieses unter gegen vom können schon sehr hier doch alle ihr seine ihre"),
    (Lang::Portuguese, "o a os as de do da dos das em no na nos nas um uma que e é para com não por mais se como mas foi ao ele ela eles elas seu sua seus suas ou ser quando muito há já está eu também só pelo pela até isso entre era depois sem mesmo aos ter quem são você foram essa num nem à às pode nós esta este esse isto aqui onde tudo todos cada então"),
    (Lang::Italian, "il lo la i gli le di del della dei delle degli da dal dalla in nel nella con su per tra fra e è che non un una uno si sono come più ma anche o se ha hanno al alla ai alle questo questa questi queste quello quella essere stato era ci suo sua suoi loro noi voi io tu lui lei cui dove quando perché così solo molto ogni tutti tutto dopo prima ancora già poi"),
];

static COMMON_IN: Lazy<HashMap<&'static str, u8>> = Lazy::new(|| {
    let mut all = HashMap::new();
    for (lang, list) in COMMON { for word in list.split(' ') { *all.entry(word).or_insert(0) |= 1 << lang as u8; } }
    all
});

/// The languages in which a lower case word is common, as bits.
pub fn common_in(word: &str) -> u8 { COMMON_IN.get(word).copied().unwrap_or(0) }

impl Lang {
    pub fn name(self) -> &'static str {
        match self {
            Lang::English => "English", Lang::Spanish => "Spanish", Lang::French => "French", Lang::German => "German",
            Lang::Portuguese => "Portuguese", Lang::Italian => "Italian", Lang::Unknown => "Not known",
        }
    }
    /// Which common words to leave out of a text in this language, as bits.
    pub fn bits(self) -> u8 { if self == Lang::Unknown { 1 << Lang::English as u8 | 1 << Lang::Spanish as u8 } else { 1 << self as u8 } }

    pub fn detect<S: AsRef<str>>(words: &[S]) -> Lang {
        if words.len() < 20 { return Lang::Unknown; }
        let mut hits = [0usize; 6];
        for w in words {
            let bits = common_in(w.as_ref());
            for (i, n) in hits.iter_mut().enumerate() { *n += usize::from(bits >> i & 1); }
        }
        let best = (0..6).rev().max_by_key(|i| hits[*i]).unwrap();
        let second = (0..6).filter(|i| *i != best).map(|i| hits[i]).max().unwrap();
        // Lists and tables have few common words; most text has over 30%.
        if hits[best] * 100 < words.len() * 6 || hits[best] < 3 || hits[best] * 10 < second * 11 { return Lang::Unknown; }
        COMMON[best].0
    }
}

// ---- Reading ease ----

pub struct Reading { pub sentences: usize, /** In the sentences. */ pub words: usize, pub ease: Option<f64>, pub grade: Option<f64> }

impl Reading {
    pub fn average(&self) -> f64 { self.words as f64 / self.sentences.max(1) as f64 }
}

/// Headings and table cells are no sentences and are left out.
pub fn reading(parts: &Parts, lang: Lang) -> Reading {
    let (mut sentences, mut words, mut syllables) = (0, 0, 0);
    for block in parts.blocks.iter().filter(|b| b.kind == Kind::Text) {
        sentences += block.sentences().len();
        for w in block.words() {
            words += 1;
            syllables += match lang { Lang::Spanish => spanish_syllables(w), _ => to_markdown_mcp::doc_intel::count_syllables(w).max(1) };
        }
    }
    let mut r = Reading { sentences, words, ease: None, grade: None };
    if words == 0 || sentences == 0 { return r; }
    let (per_sentence, per_word) = (r.average(), syllables as f64 / words as f64);
    match lang {
        Lang::English => {
            r.ease = Some(206.835 - 1.015 * per_sentence - 84.6 * per_word);
            r.grade = Some(0.39 * per_sentence + 11.8 * per_word - 15.59);
        }
        // Szigriszt-Pazos.
        Lang::Spanish => r.ease = Some(206.835 - 62.3 * per_word - per_sentence),
        _ => {}
    }
    r
}

pub fn ease_name(ease: f64, lang: Lang) -> &'static str {
    if lang == Lang::Spanish {
        // The INFLESZ scale.
        return match ease { e if e > 80.0 => "Very easy", e if e > 65.0 => "Fairly easy", e if e > 55.0 => "Normal", e if e > 40.0 => "Somewhat difficult", _ => "Very difficult" };
    }
    to_markdown_mcp::doc_intel::flesch_interpretation(ease)
}

pub fn formula(lang: Lang) -> &'static str {
    match lang { Lang::English => "Flesch", Lang::Spanish => "Szigriszt-Pazos", _ => "" }
}

fn spanish_syllables(word: &str) -> usize {
    let w: Vec<char> = word.to_lowercase().chars().collect();
    #[derive(PartialEq, Clone, Copy)]
    enum V { Strong, Weak, Stressed }
    let vowel = |i: usize| match w[i] {
        'a' | 'e' | 'o' | 'á' | 'é' | 'ó' => Some(V::Strong),
        'í' | 'ú' => Some(V::Stressed),
        // Silent in que, qui, gue, gui.
        'u' if i > 0 && matches!(w[i - 1], 'q' | 'g') && matches!(w.get(i + 1), Some('e' | 'i' | 'é' | 'í')) => None,
        'i' | 'u' | 'ü' => Some(V::Weak),
        'y' if w.get(i + 1).is_none_or(|c| !"aeiouáéíóú".contains(*c)) => Some(V::Weak),
        _ => None,
    };
    let (mut count, mut before) = (0, None);
    for i in 0..w.len() {
        let v = vowel(i);
        if let Some(v) = v {
            let joined = match before { None => false, Some(b) => v != V::Stressed && b != V::Stressed && (v == V::Weak || b == V::Weak) };
            if !joined { count += 1; }
            // In "uei" the weak vowels both belong to the strong one; but after it a strong one is new.
            before = Some(if joined && before == Some(V::Strong) { V::Strong } else { v });
        } else if w[i] != 'u' { before = None; }
    }
    count.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_leaves_out_everything_else() {
        let md = "---\ntitle: Secret words here\n---\n# Big *Title*\n\nRun `ls -l` on [the page](https://a.b/c) | see https://x.y/z 42 times.\nIt's re-read.\n\n```sh\necho one two\n```\n\n- item [[Other note|shown]]\n  - inner\n\n| A | B |\n|---|---|\n| cell | 9 |\n\n> [!note] Mind this\n\n<b>raw</b> $x + y$\n";
        let p = read(md, Format::Markdown);
        assert_eq!(p.all_words().join(" "), "big title run on the page see times it's re-read item shown inner a b cell mind this raw");
        assert_eq!(p.code_words, 5);
        assert!(p.properties);
        assert_eq!(p.links.iter().map(|l| (l.target.as_str(), l.wiki, l.line)).collect::<Vec<_>>(), [("https://a.b/c", false, 6), ("Other note", true, 13)]);
        let lines: Vec<_> = p.blocks.iter().map(|b| (b.line, b.shown())).collect();
        assert_eq!(lines[0], (4, "Big Title".to_string()));
        assert!(lines[1].0 == 6 && lines[1].1.starts_with("Run ls -l on the page"), "{lines:?}");
        assert!(lines.contains(&(14, "inner".to_string())) && lines.contains(&(18, "cell".to_string())), "{lines:?}");
    }

    #[test]
    fn other_formats() {
        let html = "<html><style>p { color: red }</style>\n<p>Hello <b>w</b>orld &amp; all</p><script>var x = '<p>';</script>\n<p>Two</p>";
        assert_eq!(read(html, Format::Html).all_words().join(" "), "hello world all two");
        assert_eq!(read("one two\nthree\n\nfour", Format::Plain).blocks.len(), 2);
        assert_eq!(read("let a = 1;", Format::Code).word_count(), 0);
        assert_eq!([Format::of("a/b.MD"), Format::of("LICENSE"), Format::of("x.rs"), Format::of("")], [Format::Markdown, Format::Plain, Format::Code, Format::Markdown]);
        assert_eq!(words("C++ and C# are—not 100% 日本語 a/b naïve _x_"), ["C++", "and", "C#", "are", "not", "日本語", "a", "b", "naïve", "x"]);
    }

    #[test]
    fn sentences_end_where_they_should() {
        let n = |t| sentences(t).len();
        assert_eq!(n("Version 0.6.7 is out. It works, e.g. on Linux. Dr. Who? Yes!"), 4);
        assert_eq!(n("J. Smith wrote it... then left. \"Stop.\" He did"), 3);
        assert_eq!(n("1. First thing. 2 more"), 2);
        assert_eq!(n("今日は。明日は！"), 2);
        assert_eq!(n("Use \u{1}a. B. c\u{2} now."), 1);
        assert_eq!(n("... !"), 0);
    }

    #[test]
    fn languages_and_ease() {
        let en = "This is the first note of the vault, and it has a few words that are very easy to read. We can see how it goes when the text is short.";
        let es = "El gato y el perro de la casa están en el jardín porque hace un día muy bonito. Los niños juegan con ellos y después van a la escuela.";
        let ease = |t: &str| { let p = read(t, Format::Markdown); let l = Lang::detect(&p.all_words()); (l, reading(&p, l)) };
        let (l, r) = ease(en);
        assert!(l == Lang::English && r.sentences == 2 && r.ease.unwrap() > 80.0 && r.grade.is_some());
        let (l, r) = ease(es);
        assert!(l == Lang::Spanish && r.sentences == 2 && r.ease.unwrap() > 65.0 && r.grade.is_none(), "{:?}", r.ease);
        let (l, r) = ease("Le chat et le chien sont dans le jardin parce que la maison est trop petite pour eux, et ils ne veulent pas rester avec nous.");
        assert!(l == Lang::French && r.ease.is_none());
        assert_eq!(Lang::detect(&["alpha"; 40]), Lang::Unknown);
        assert_eq!(Lang::detect(&["the"; 5]), Lang::Unknown);
        for (word, n) in [("canción", 2), ("guerra", 2), ("día", 2), ("ciudad", 2), ("leer", 2), ("pingüino", 3), ("queso", 2), ("averiguáis", 4), ("y", 1), ("muy", 1), ("ley", 1), ("aéreo", 4), ("computadora", 5), ("huevo", 2), ("oído", 3)] {
            assert_eq!(spanish_syllables(word), n, "{word}");
        }
    }
}
