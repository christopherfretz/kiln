//! [lex.ext], [cpp.replace]. Only the severity changes for an adjacent macro.
mod common;

use kiln_lex::{CStd, Std};
use kiln_pp::{MemoryResolver, PrintOptions};

const HEADER: &str =
    include_str!("../../../tests/conformance/lex.ext/Inputs/literal-suffix/ro/vfmt.h");

#[test]
fn header_warning_points_at_the_macro_and_respects_system_headers() {
    for (std, gnu) in [(Std::Cxx17, false), (Std::Cxx23, true)] {
        let run = |resolver| {
            common::run_with("#include <vfmt.h>\n", resolver, PrintOptions::default(), |o| {
                o.std = std;
                o.gnu = gnu;
            })
        };
        let user = run(MemoryResolver::new().with_header("vfmt.h", HEADER));
        assert_eq!(
            user.diags,
            [
                "4:69: warning: invalid suffix on literal; C++11 requires a space between literal and identifier"
            ]
        );
        assert!(user.text.contains(r#""count %""lu""\n""#));
        let system = run(MemoryResolver::new().with_system_header("vfmt.h", HEADER));
        assert!(system.diags.is_empty());
        assert_eq!(user.text, system.text);
    }
}

#[test]
fn suffix_tokens_are_unchanged() {
    common::check("#define _fmt 1\n#define s 2\n\"x\"_fmt \"x\"s\n", "\"x\"_fmt \"x\"s\n");
    common::check_diags(
        "#define FMT() 3\n\"x\"FMT\n\"y\"F\\\nMT()\n",
        "\n\"x\"FMT\n\"y\"3\n",
        &[
            "2:4: warning: invalid suffix on literal; C++11 requires a space between literal and identifier",
            "3:4: warning: invalid suffix on literal; C++11 requires a space between literal and identifier",
        ],
    );
}

#[test]
fn c_has_no_literal_suffix_warning() {
    let out = common::run_with(
        "#define FMT \"lu\"\n\"%\"FMT\n",
        MemoryResolver::new(),
        PrintOptions::default(),
        |o| o.c = Some(CStd::C17),
    );
    assert!(out.diags.is_empty());
    assert_eq!(out.text.trim(), r#""%""lu""#);
}

#[test]
fn pragma_relex_uses_the_same_macro_table() {
    let out = common::pp(
        r#"#define FMT "lu"
_Pragma("ignored \"%\"FMT")
"#,
    );
    assert_eq!(
        out.diags,
        [
            "2:1: warning: invalid suffix on literal; C++11 requires a space between literal and identifier"
        ]
    );
}
