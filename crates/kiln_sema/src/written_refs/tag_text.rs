//! Whether a type name follows a tag keyword, read from the source text
//! (spec/ast.md §18.16.5 P, WP-5689): for rows carried in a PCH or module
//! image, which no longer have what the parser noted when it recorded them.

/// Words after which a type name may stand without a macro or attribute in
/// between.
const PLAIN_WORDS: [&str; 22] = [
    "alignof",
    "const",
    "consteval",
    "constexpr",
    "constinit",
    "do",
    "else",
    "explicit",
    "extern",
    "inline",
    "mutable",
    "new",
    "register",
    "return",
    "sizeof",
    "static",
    "thread_local",
    "throw",
    "typedef",
    "typename",
    "virtual",
    "volatile",
];

/// Whether the last token of `text`, what a file holds before a type name,
/// is `struct`, `class`, `union` or `enum`. `None` when the text does not
/// tell: the token is a word that a macro may stand for, or ends an
/// attribute or a macro's arguments, or the comments cannot be told apart.
pub(super) fn ends_with_tag_keyword(mut text: &str) -> Option<bool> {
    let last = loop {
        text = text.trim_end_matches(|c: char| c.is_ascii_whitespace() || c == '\\');
        if let Some(inner) = text.strip_suffix("*/") {
            let start = inner.rfind("/*")?;
            if inner[start..].contains("*/") {
                return None;
            }
            text = &text[..start];
            continue;
        }
        let start = logical_line_start(text);
        let line = &text[start..];
        if ["#", "%:"].iter().any(|hash| line.trim_start().starts_with(hash)) {
            text = &text[..start];
            continue;
        }
        match line.find("//") {
            // The slashes may stand in a block comment or a literal.
            Some(at) if line.contains("*/") || line[..at].contains(['"', '\'']) => return None,
            Some(at) => text = &text[..start + at],
            None => break line,
        }
    };
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let word = &last[last.trim_end_matches(is_word).len()..];
    match word {
        "struct" | "class" | "union" | "enum" => Some(true),
        "" if last.ends_with(|c: char| matches!(c, ')' | ']' | '$') || !c.is_ascii()) => None,
        "" => Some(false),
        _ => PLAIN_WORDS.contains(&word).then_some(false),
    }
}

/// The start of the last line of `text`, with the lines that end in a
/// backslash before it.
fn logical_line_start(text: &str) -> usize {
    let mut start = text.len();
    loop {
        start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let before = &text[..start];
        let spliced = before.strip_suffix('\n').map(|b| b.strip_suffix('\r').unwrap_or(b));
        if !spliced.is_some_and(|b| b.ends_with('\\')) {
            return start;
        }
        start -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::ends_with_tag_keyword;

    #[test]
    fn a_tag_keyword_is_found_behind_blanks_comments_and_directives() {
        for text in [
            "struct ",
            "int a;\nclass\n  ",
            "union /* one */ /* two\nlines */ ",
            "enum // why\n",
            "struct\n#define N 1\n",
            "struct\n%:define N 1;\n",
            "struct\n#define N \\\n  class X\n",
            "struct\r\n#define N \\\r\n  class X;\r\n",
            "struct \\\n",
            "struct \\\r\n",
            "(struct ",
            "/* a */ struct ",
        ] {
            assert_eq!(ends_with_tag_keyword(text), Some(true), "{text:?}");
        }
    }

    #[test]
    fn plain_text_without_a_tag_keyword_is_told() {
        for text in [
            "",
            "int a;\n",
            "// a struct\n",
            "/* struct */ ",
            "#define K struct\n",
            "#define K \\\n  struct\n",
            "struct A *p; const ",
            "f(",
            "a ? b : ",
            "std::vector<",
            "\"struct\" ",
        ] {
            assert_eq!(ends_with_tag_keyword(text), Some(false), "{text:?}");
        }
        for word in super::PLAIN_WORDS {
            assert_eq!(ends_with_tag_keyword(&format!("; {word} ")), Some(false), "{word}");
        }
    }

    #[test]
    fn what_a_macro_or_an_attribute_may_hide_is_not_told() {
        for text in [
            "struct EMPTY ",
            "KW ",
            "a_struct ",
            "struct __attribute__((unused)) ",
            "struct [[x]] ",
            "struct MAKE(1) ",
            "struct K$ ",
            "struct \u{c9} ",
            "/* // */ struct ",
            "/* a */ struct // b */\n",
            "f(\"http://a\"); struct ",
            "f('//'); struct ",
            "no start */ ",
        ] {
            assert_eq!(ends_with_tag_keyword(text), None, "{text:?}");
        }
    }
}
