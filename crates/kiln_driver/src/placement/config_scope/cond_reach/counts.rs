//! Count real graph builds, product walks and reverse implication analyses
//! on the front-end thread. Timing thresholds depend on the host.
use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::Arc;

use kiln_pp::PpRecordScope;
use kiln_source::Overlay;

use crate::PlacementOptions;
use crate::front_end::{FrontEndOptions, run_front_end};

thread_local! {
    pub(in super::super) static GRAPHS: Cell<usize> = const { Cell::new(0) };
    pub(in super::super) static TRAVERSALS: Cell<usize> = const { Cell::new(0) };
    pub(super) static IMPLICATIONS: Cell<usize> = const { Cell::new(0) };
}

fn counts(source: &str, compat: u8) -> (usize, usize, usize) {
    let input = std::env::temp_dir().join(format!("wp5333-{}.cpp", std::process::id()));
    let mut overlay = Overlay::new();
    overlay.create(&input, Arc::from(source.as_bytes())).unwrap();
    let options = FrontEndOptions {
        pp_record: true,
        pp_record_scope: PpRecordScope::Full,
        decl_extents: true,
        overlay: Some(Arc::new(overlay)),
        ..FrontEndOptions::default()
    };
    let args = [
        "-std=c++20".to_owned(),
        format!("-fclang-compat={compat}"),
        "-fsyntax-only".to_owned(),
        input.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options, |fe| {
        GRAPHS.set(0);
        TRAVERSALS.set(0);
        IMPLICATIONS.set(0);
        let at = u32::try_from(source.rfind("int moved();").unwrap()).unwrap();
        fe.placement_admissible_with_options(fe.main_file.unwrap(), at, &PlacementOptions::off())
            .unwrap();
        (GRAPHS.get(), TRAVERSALS.get(), IMPLICATIONS.get())
    })
    .unwrap();
    assert_eq!((report.driver_errors, report.errors), (0, 0), "{:?}", report.first_error);
    report.value.unwrap()
}

const END: &str = "namespace legacy { int a; int moved(); }\n";

#[test]
fn no_reachable_paste_needs_no_graph() {
    let src = format!(
        "#define UNUSED(a,b) a##b\n#define X 1\n#define Y X\n#if Y && defined(UNUSED)\n#endif\n{END}"
    );
    for compat in [19, 22] {
        assert_eq!(counts(&src, compat), (0, 0, 0));
    }
}

fn table(mode: &str, sites: usize) -> String {
    let mut src = "#define CAT_(a,b) a##b\n#define CAT(a,b) CAT_(a,b)\n#define INC(x) CAT(INC_, x)\n#define DEC(x) CAT(DEC_, x)\n".to_owned();
    for k in 0..256 {
        writeln!(src, "#define INC_{k} {}\n#define DEC_{} {k}", k + 1, k + 1).unwrap();
    }
    for k in 0..sites {
        let n = k + 1;
        let test = match mode {
            "alternating" if k % 2 == 1 => format!("DEC({n}) < INC({k})"),
            "hex" if k % 2 == 1 => format!("INC({k:#x}) > DEC({n:#x})"),
            "mixed" => format!("INC({k:#x}) > DEC({n})"),
            "identical" => "INC(0) > DEC(1)".to_owned(),
            _ => format!("INC({k}) > DEC({n})"),
        };
        if mode == "nested" {
            writeln!(src, "#ifdef GUARD_{k}").unwrap();
        }
        writeln!(src, "#if {test}\n#endif").unwrap();
        if mode == "nested" {
            src.push_str("#endif\n");
        }
    }
    src.push_str(END);
    src
}

#[test]
fn numeric_tables_share_full_product_traversals() {
    for compat in [19, 22] {
        for (mode, sites, expected) in [
            ("plain", 1, (1, 1, 0)),
            ("identical", 100, (1, 1, 0)),
            ("plain", 200, (1, 1, 1)),
            ("nested", 200, (1, 1, 1)),
            ("alternating", 200, (1, 2, 2)),
            ("hex", 200, (1, 2, 1)),
            ("mixed", 200, (1, 1, 1)),
        ] {
            let observed = counts(&table(mode, sites), compat);
            assert_eq!(observed, expected, "{mode} x {sites}, compat {compat}");
        }
    }
}

#[test]
fn an_arm_local_table_is_not_reused_outside_its_binding_prefix() {
    let first = table("plain", 1);
    let definitions = first.strip_suffix(END).unwrap();
    let src = format!("#if 1\n{definitions}#endif\n#if INC(2) > DEC(3)\n#endif\n{END}");
    for compat in [19, 22] {
        assert_eq!(counts(&src, compat), (1, 2, 0));
    }
}

/// WP-5364. These sources of instability can coincide in a real record.
/// Isolate each one before other placement rules can mask its effect.
#[test]
fn wp5364_raw_paste_requires_an_unchanged_user_binding() {
    use super::{Inputs, Interner, NameTable};

    let syms = Interner::new();
    let id = syms.intern("CAT");
    let mut inputs = Inputs::default();
    let mut table = NameTable::new();
    assert!(inputs.stable(id, &table));
    table.entries.entry(id).or_default().cmdline = true;
    assert!(!inputs.stable(id, &table));
    table = NameTable::new();
    table.entries.entry(id).or_default().has_undef = true;
    assert!(!inputs.stable(id, &table));
    table = NameTable::new();
    table.mark_pragma_macro(id, None);
    assert!(!inputs.stable(id, &table));
    inputs.invalidate(id);
    assert!(!inputs.stable(id, &NameTable::new()));
}
