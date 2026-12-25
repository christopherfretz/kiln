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

/// Directives that leave the tokens before the name as they are. Others may
/// skip a part of the text or bring tokens of another file. `""` is the null
/// directive.
const TRANSPARENT_DIRECTIVES: [&str; 5] = ["", "define", "line", "pragma", "undef"];

/// Whether the last token of `text`, what a file holds before a type name,
/// is `struct`, `class`, `union` or `enum`. `None` when the text does not
/// tell: a conditional directive or an `#include` stands before the name, or
/// nothing (the token is in the file that includes this one), or the token is
/// a word that a macro may stand for or ends an attribute or a macro's
/// arguments, or comments, splices or trigraphs make the text unclear.
pub(super) fn ends_with_tag_keyword(mut text: &str) -> Option<bool> {
    let last = loop {
        text =
            text.trim_end_matches(|c: char| c.is_ascii_whitespace() || matches!(c, '\\' | '\x0b'));
        if let Some(inner) = text.strip_suffix("*/") {
            let start = inner.rfind("/*")?;
            // With a second `/*` before it, this one may stand in the comment.
            let before = &inner[..start];
            if inner[start..].contains("*/") || before.rfind("/*") > before.rfind("*/") {
                return None;
            }
            text = &text[..start];
            continue;
        }
        let start = logical_line_start(text);
        let line = &text[start..];
        let hash = line.trim_start();
        if let Some(directive) = hash.strip_prefix('#').or_else(|| hash.strip_prefix("%:")) {
            let directive = directive.trim_start_matches([' ', '\t']);
            let end = directive.find(|c| !is_word(c)).unwrap_or(directive.len());
            // `#/**/if` and `#i\` have no name here: only a bare `#` is null.
            if end == 0 && !directive.is_empty()
                || !TRANSPARENT_DIRECTIVES.contains(&&directive[..end])
                || directive[end..].starts_with('\\')
            {
                return None;
            }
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
    // A directive behind a comment, or one whose comment ends on this line.
    let comment_from_above = last.find("*/").is_some_and(|end| !last[..end].contains("/*"));
    if last.is_empty() || comment_from_above || ["#", "%:", "??"].iter().any(|t| last.contains(t)) {
        return None;
    }
    let word = &last[last.trim_end_matches(is_word).len()..];
    match word {
        "struct" | "class" | "union" | "enum" => Some(true),
        "" if last.ends_with(|c: char| matches!(c, ')' | ']' | '$') || !c.is_ascii()) => None,
        // `:>` is `]`.
        "" if last.ends_with(":>") => None,
        "" => Some(false),
        // The word may go on in front of a line splice.
        _ if last.contains('\\') => None,
        _ => PLAIN_WORDS.contains(&word).then_some(false),
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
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
            "struct\n#undef N\n",
            "struct\n#pragma pack(1)\n",
            "struct\n#line 7\n",
            "struct\n#\n",
            "struct\n # \tdefine N 1\n",
            "struct\x0b",
        ] {
            assert_eq!(ends_with_tag_keyword(text), Some(true), "{text:?}");
        }
    }

    #[test]
    fn plain_text_without_a_tag_keyword_is_told() {
        for text in [
            "int a;\n",
            "int a; // a struct\n",
            "int a; /* struct */ ",
            "int a;\n#define K struct\n",
            "int a;\n#define K \\\n  struct\n",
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
            "struct /* a */ ; */ ",
            "struct /* a;\n; /* b */ ",
            "struct <:<:x:>:> ",
            "struct _Pragma(\"pack()\") ",
            "struct __attribute__((\nunused\n)) ",
        ] {
            assert_eq!(ends_with_tag_keyword(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_directive_that_may_change_the_token_before_the_name_is_not_told() {
        for directive in [
            "if 0",
            "ifdef A",
            "ifndef A",
            "elif 0",
            "elifdef A",
            "elifndef A",
            "else",
            "endif",
            "include \"n.h\"",
            "include_next <n.h>",
            "import \"n.h\"",
            "embed \"n\"",
            "other",
            "/**/if 0",
            "i\\\nf 0",
            "\\\nif 0",
            "define\\\nd",
        ] {
            for hash in ["#", " #", "# ", "%:", "/* a */ #"] {
                let text = format!("int x;\n{hash}{directive}\n");
                assert_eq!(ends_with_tag_keyword(&text), None, "{text:?}");
            }
        }
        for text in [
            // The token is in the including file.
            "",
            "// a struct\n",
            "/* struct */ ",
            "#define K struct\n",
            // The end of a directive that starts further up.
            "struct\n#define N /* a\n */ ;\n",
            "struct\n/* a */ #define N ;\n",
            "struct\n/* a */ %:define N ;\n",
            // Trigraphs, for `#`, for a backslash before a line end.
            "struct\n??=define N ;\n",
            "struct ??/\n",
            // One word over two lines.
            "a_\\\nconst ",
        ] {
            assert_eq!(ends_with_tag_keyword(text), None, "{text:?}");
        }
    }
}
