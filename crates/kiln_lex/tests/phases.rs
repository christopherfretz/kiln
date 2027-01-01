//! Translation phases 1 and 2: [lex.phases]/1.1-1.2, [lex.charset].
mod common;
use common::{cxx26, diag_kinds, dump_of, lex, lex_with, spellings, std};
use kiln_lex::{LexDiagKind as D, LexOptions, Std, TokFlags};

/// [lex.phases]/1.2: a backslash-newline is deleted, even inside a token.
#[test]
fn lex_phases_2_splice_inside_identifier() {
    let l = lex("ab\\\ncd ef\n");
    assert_eq!(l.idents, ["abcd", "ef"]);
    assert_eq!(l.spellings, ["abcd", "ef"]);
    assert!(l.tokens[0].has(TokFlags::NEEDS_CLEANING));
    assert!(!l.tokens[1].has(TokFlags::NEEDS_CLEANING));
    assert_eq!(l.diags.len(), 0);
}

/// [lex.phases]/1.2: CRLF and lone CR are line terminators for splicing.
#[test]
fn lex_phases_2_splice_crlf_and_cr() {
    assert_eq!(lex("a\\\r\nb").idents, ["ab"]);
    assert_eq!(lex("a\\\rb").idents, ["ab"]);
}

/// The example of spec/lex.md "Phases 1–2": a token's span starts at the
/// splice directly before it, and `skip_line_splices` gives its first byte.
#[test]
fn lex_phases_2_first_byte_after_a_splice() {
    let src = "x \\\nname";
    let l = lex(src);
    let (x, name) = (l.tokens[0].span, l.tokens[1].span);
    let lo = (name.lo.to_raw() - x.lo.to_raw()) as usize;
    assert_eq!((lo, name.hi.to_raw() - name.lo.to_raw()), (2, 6));
    let first = kiln_lex::skip_line_splices(src, lo, false);
    assert_eq!((first, &src[first..]), (4, "name"));
}

/// [lex.phases]/1.2: splices inside punctuators and pp-numbers.
#[test]
fn lex_phases_2_splice_inside_punct_and_number() {
    assert_eq!(
        dump_of("<\\\n<=\\\n 1\\\n2\n"),
        "lesslessequal '<<=' [StartOfLine] [UnClean]\nnumeric_constant '12' [LeadingSpace] [UnClean]\n"
    );
}

/// [lex.phases]/1.2 (clang extension): whitespace between `\` and the
/// newline still splices, with a warning.
#[test]
fn lex_phases_2_backslash_space_newline() {
    let l = lex("a\\  \nb\n");
    assert_eq!(l.idents, ["ab"]);
    assert_eq!(l.diags.iter().map(|d| d.0).collect::<Vec<_>>(), [D::BackslashNewlineSpace]);
}

/// [lex.phases]/1.2: a splice at end of file is diagnosed.
#[test]
fn lex_phases_2_backslash_newline_at_eof() {
    let k = diag_kinds("a\n\\\n", cxx26());
    assert!(k.contains(&D::BackslashNewlineEof), "{k:?}");
    let l = lex("a\n\\\n");
    assert_eq!(l.idents, ["a"]);
    assert_eq!(l.tokens.len(), 1);
}

/// [lex.phases]/1.2: a file not ending in a newline is accepted
/// (diagnosed as a pedantic extension, like clang's `-Wnewline-eof`).
#[test]
fn lex_phases_2_no_newline_at_eof() {
    assert_eq!(diag_kinds("a", cxx26()), [D::NoNewlineAtEof]);
    assert_eq!(diag_kinds("a\n", cxx26()).len(), 0);
    assert_eq!(diag_kinds("", cxx26()).len(), 0);
}

/// [lex.phases]/1.1: a UTF-8 BOM at the start is not part of the text.
#[test]
fn lex_phases_1_bom_skipped() {
    let l = lex("\u{FEFF}a\n");
    assert_eq!(l.dump, "identifier 'a' [StartOfLine]\n");
    assert_eq!(l.diags.len(), 0);
}

/// [lex.phases] (C++14 and earlier): trigraphs are replaced when enabled.
#[test]
fn lex_phases_1_trigraphs_enabled() {
    let opts = LexOptions { trigraphs: true, ..std(Std::Cxx14) };
    let l = lex_with("??=define x ??( ??) ??< ??> ??' ??! ??-\n", opts);
    assert_eq!(l.spellings, ["#", "define", "x", "[", "]", "{", "}", "^", "|", "~"]);
    assert!(l.diags.iter().all(|d| matches!(d.0, D::TrigraphConverted { .. })));
    assert_eq!(l.diags.len(), 8);
}

/// [lex.phases] (C++14 and earlier): `??/` followed by a newline splices.
#[test]
fn lex_phases_1_trigraph_backslash_splice() {
    let opts = LexOptions { trigraphs: true, ..std(Std::Cxx14) };
    assert_eq!(lex_with("a??/\nb\n", opts).idents, ["ab"]);
}

/// [diff.cpp14.lex]: trigraphs are not replaced in C++17; `??=` is three
/// punctuators, and in literals they are diagnosed as ignored.
#[test]
fn lex_phases_1_trigraphs_disabled() {
    let l = lex("??= \"??=\"\n");
    assert_eq!(l.spellings, ["?", "?", "=", "\"??=\""]);
    assert!(l.diags.iter().any(|d| matches!(d.0, D::TrigraphIgnored { ch: '#' })));
}

/// [lex.phases]/1.3 (implementation): NUL is whitespace, diagnosed.
#[test]
fn lex_phases_null_is_whitespace() {
    let l = lex("a\0b\n");
    assert_eq!(l.idents, ["a", "b"]);
    assert!(l.tokens[1].has(TokFlags::LEADING_SPACE));
    assert_eq!(l.diags.iter().map(|d| d.0).collect::<Vec<_>>(), [D::NullCharacter]);
}

/// [lex.charset]: Unicode whitespace separates tokens (diagnosed).
#[test]
fn lex_phases_unicode_whitespace() {
    let l = lex("a\u{3000}b\n");
    assert_eq!(l.idents, ["a", "b"]);
    assert!(l.tokens[1].has(TokFlags::LEADING_SPACE));
    assert_eq!(l.diags[0].0, D::UnicodeWhitespace { ch: '\u{3000}' });
}

/// [lex.phases]/1.2: spellings drop splices; spans still cover the source.
#[test]
fn lex_phases_2_spelling_and_span() {
    let l = lex("x\\\ny\n");
    assert_eq!(l.spellings, ["xy"]);
    assert_eq!(spellings("  foo\\\n\\\nbar  "), "foobar");
}

/// [lex.phases]/1.2: bounded clean scan handles tokens straddling chunk
/// boundaries (64 B, 256 B, 1 KiB, 4 KiB, 8 KiB) cleanly and with splices
/// or trigraphs inside the straddling token (WP-3802).
#[test]
fn lex_phases_2_chunk_boundary_straddle() {
    // Clean token straddling each candidate chunk boundary.
    for &boundary in &[64usize, 256, 1024, 4096, 8192] {
        // Fill with clean two-byte tokens ("a ") so the lexer reaches `boundary`
        // across multiple refills, then place an identifier straddling it.
        let mut src = String::new();
        while src.len() + 4 < boundary {
            src.push_str("a ");
        }
        let pad_count = src.len() / 2;
        src.push_str("straddle_token_clean\n");
        let l = lex(&src);
        assert_eq!(l.idents.len(), pad_count + 1);
        assert_eq!(l.idents[pad_count], "straddle_token_clean");
        assert!(!l.tokens[pad_count].has(TokFlags::NEEDS_CLEANING));
        assert!(l.diags.is_empty());

        // Same boundary, but the straddling token contains a splice with space
        // right past the boundary.
        let mut src_spliced = String::new();
        while src_spliced.len() + 4 < boundary {
            src_spliced.push_str("a ");
        }
        let pad_s = src_spliced.len() / 2;
        src_spliced.push_str("strad\\ \ndle_spliced\n");
        let ls = lex(&src_spliced);
        assert_eq!(ls.idents[pad_s], "straddle_spliced");
        assert!(ls.tokens[pad_s].has(TokFlags::NEEDS_CLEANING));
        assert_eq!(ls.diags.iter().map(|d| d.0).collect::<Vec<_>>(), [D::BackslashNewlineSpace]);
    }
}

/// [lex.phases]/1.2: a line splice starting at the exact first byte after a
/// clean-scan chunk boundary (both inside a token and starting the next token)
/// is detected, cleaned, and diagnosed (WP-3802).
#[test]
fn lex_phases_2_splice_immediately_after_chunk_boundary() {
    for &boundary in &[64usize, 256, 1024, 4096] {
        // Sweep offsets around `boundary` so whichever exact offset the chunk
        // bound lands on is hit directly as the very next byte.
        for delta in 0..16usize {
            let target = boundary.saturating_sub(8) + delta;
            let mut src = String::new();
            while src.len() + 2 <= target {
                src.push_str("a ");
            }
            if src.len() < target {
                src.push(' ');
            }
            assert_eq!(src.len(), target);
            // Case A: splice immediately starts the token at `target`.
            let mut a = src.clone();
            a.push_str("\\ \nxyz\n");
            let la = lex(&a);
            assert_eq!(la.idents.last().map(String::as_str), Some("xyz"));
            assert!(la.tokens.last().unwrap().has(TokFlags::NEEDS_CLEANING));
            assert_eq!(
                la.diags.iter().map(|d| d.0).collect::<Vec<_>>(),
                [D::BackslashNewlineSpace]
            );

            // Case B: token begins just before `target` and the `\` sits at `target`.
            let mut b = String::new();
            while b.len() + 2 <= target.saturating_sub(3) {
                b.push_str("a ");
            }
            while b.len() < target.saturating_sub(3) {
                b.push(' ');
            }
            b.push_str("pre\\ \nsuf\n");
            let lb = lex(&b);
            assert_eq!(lb.idents.last().map(String::as_str), Some("presuf"));
            assert!(lb.tokens.last().unwrap().has(TokFlags::NEEDS_CLEANING));
            assert_eq!(
                lb.diags.iter().map(|d| d.0).collect::<Vec<_>>(),
                [D::BackslashNewlineSpace]
            );
        }
    }
}

/// [lex.phases]/1.1-1.2: non-trigraph `?`, trigraphs on/off with diagnostics,
/// and line splices inside tokens (`\r\n`, spaces before newline) across long
/// clean runs (WP-3802).
#[test]
fn lex_phases_2_trigraphs_question_and_splices_after_clean_run() {
    let prefix = "x ".repeat(2200); // > 4 KiB clean prefix

    // Non-trigraph `?` in operator and string literal: no cleaning, no diag.
    let q_src = format!("{prefix}a ? b : c \"a?b\" \"??z\"\n");
    let lq = lex(&q_src);
    assert!(lq.diags.is_empty(), "{:?}", lq.diags);
    assert!(lq.tokens.iter().all(|t| !t.has(TokFlags::NEEDS_CLEANING)));

    // Trigraphs ON: `??=` and `??/\r\n` converted with diagnostics.
    let tri_on = LexOptions { trigraphs: true, ..std(Std::Cxx14) };
    let t_src = format!("{prefix}??= ab??/\r\ncd \"??(\"\n");
    let lt = lex_with(&t_src, tri_on);
    let tail: Vec<&str> = lt.spellings[2200..].iter().map(String::as_str).collect();
    assert_eq!(tail, ["#", "abcd", "\"[\""]);
    assert!(lt.tokens[2200].has(TokFlags::NEEDS_CLEANING));
    assert!(lt.tokens[2201].has(TokFlags::NEEDS_CLEANING));
    assert!(lt.tokens[2202].has(TokFlags::NEEDS_CLEANING));
    assert_eq!(
        lt.diags.iter().map(|d| d.0).collect::<Vec<_>>(),
        [
            D::TrigraphConverted { ch: '#' },
            D::TrigraphConverted { ch: '\\' },
            D::TrigraphConverted { ch: '[' },
        ]
    );

    // Trigraphs OFF: `??=` outside and inside literal diagnosed as ignored.
    let t_off_src = format!("{prefix}??= \"??=\"\n");
    let lo = lex(&t_off_src);
    let tail_off: Vec<&str> = lo.spellings[2200..].iter().map(String::as_str).collect();
    assert_eq!(tail_off, ["?", "?", "=", "\"??=\""]);
    assert_eq!(
        lo.diags.iter().map(|d| d.0).collect::<Vec<_>>(),
        [D::TrigraphIgnored { ch: '#' }, D::TrigraphIgnored { ch: '#' }]
    );

    // Line splice with `\r\n` and trailing spaces inside a token after > 4 KiB.
    let sp_src = format!("{prefix}foo\\\r\nbar baz\\  \r\nqux\n");
    let lsp = lex(&sp_src);
    assert_eq!(lsp.idents[2200], "foobar");
    assert_eq!(lsp.idents[2201], "bazqux");
    assert!(lsp.tokens[2200].has(TokFlags::NEEDS_CLEANING));
    assert!(lsp.tokens[2201].has(TokFlags::NEEDS_CLEANING));
    assert_eq!(lsp.diags.iter().map(|d| d.0).collect::<Vec<_>>(), [D::BackslashNewlineSpace]);
}

/// [lex.phases]/1.2 (clang `Lexer::getEscapedNewLineSize`, WP-3802):
/// `\<LF><CR>` (`\n\r` after backslash) is ONE line splice, matching
/// clang 19 and clang 22 on punctuators (`>>`), identifiers (`ab`),
/// numbers (`10`), string literals, `//` comments, block comment `*/`,
/// backslash-space splices, and trigraph `??/` splices.
#[test]
fn lex_phases_2_splice_lf_cr_clang_parity() {
    // 1. Punctuator `>>` across `\<LF><CR>`.
    let shift = lex("n>\\\n\r>1\n");
    assert_eq!(shift.spellings, ["n", ">>", "1"]);
    assert!(shift.tokens[1].has(TokFlags::NEEDS_CLEANING));
    assert!(shift.diags.is_empty(), "{:?}", shift.diags);

    // 2. Identifier `ab` and pp-number `10` across `\<LF><CR>`.
    let id = lex("a\\\n\rb\n");
    assert_eq!(id.idents, ["ab"]);
    assert!(id.tokens[0].has(TokFlags::NEEDS_CLEANING));
    assert!(id.diags.is_empty(), "{:?}", id.diags);

    let num = lex("1\\\n\r0\n");
    assert_eq!(num.spellings, ["10"]);
    assert!(num.tokens[0].has(TokFlags::NEEDS_CLEANING));
    assert!(num.diags.is_empty(), "{:?}", num.diags);

    // 3. String literal across `\<LF><CR>` is valid (not unterminated).
    let s = lex("const char* s = \"a\\\n\rb\";\n");
    assert_eq!(s.spellings, ["const", "char", "*", "s", "=", "\"ab\"", ";"]);
    assert!(s.tokens[5].has(TokFlags::NEEDS_CLEANING));
    assert!(s.diags.is_empty(), "{:?}", s.diags);

    // 4. `//` comment across `\<LF><CR>` continues through the next line.
    let c = lex("// hi\\\n\rstill comment\nint x;\n");
    assert_eq!(c.spellings, ["int", "x", ";"]);
    assert_eq!(c.diags.iter().map(|d| d.0).collect::<Vec<_>>(), [D::MultiLineLineComment]);

    // 5. Horizontal whitespace between `\` and `\n\r` still splices as one.
    let sp = lex("a\\ \n\rb\n");
    assert_eq!(sp.idents, ["ab"]);
    assert_eq!(sp.diags.iter().map(|d| d.0).collect::<Vec<_>>(), [D::BackslashNewlineSpace]);

    // 6. Block comment `*/` split by `\<LF><CR>`.
    let bc = lex("/* *\\\n\r/ int y;\n");
    assert_eq!(bc.spellings, ["int", "y", ";"]);
    assert_eq!(
        bc.diags.iter().map(|d| d.0).collect::<Vec<_>>(),
        [D::EscapedNewlineBlockCommentEnd]
    );

    // 7. Trigraph `??/\n\r` with trigraphs enabled.
    let tri = LexOptions { trigraphs: true, ..std(Std::Cxx14) };
    let lt = lex_with("a??/\n\rb\n", tri);
    assert_eq!(lt.idents, ["ab"]);
    assert_eq!(
        lt.diags.iter().map(|d| d.0).collect::<Vec<_>>(),
        [D::TrigraphConverted { ch: '\\' }]
    );

    // 8. Non-spliced `\n\r` is still a line ending, and `\<LF><CR><LF>` ends the line.
    assert_eq!(lex("a\n\rb\n").idents, ["a", "b"]);
    assert_eq!(lex("a\\\n\r\nb\n").idents, ["a", "b"]);
}
