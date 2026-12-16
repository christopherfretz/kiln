//! WP-4646: record partial-head instantiation sites in every mode and
//! preserve them through PCH snapshots and native declaration images.

use kiln_ast::QualType;
use kiln_ast::decl::DeclKind;
use kiln_ast::types::TemplateArg;

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;

fn kiln(flags: &[&str], args: &[&str], check: Option<Check>) -> String {
    let args = flags.iter().chain(args).map(|s| (*s).to_owned()).collect::<Vec<_>>();
    OBSERVER.with(|o| *o.borrow_mut() = check);
    let capture = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(capture.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let probe = std::env::var("WP_4646_ARTIFACTS").unwrap();
    let code = crate::run_as(&format!("{probe}/old-tool/kiln++"), &args, io);
    let stderr = capture.text();
    assert_eq!(code, 0, "kiln++ {args:?}\n{stderr}");
    OBSERVER.with(|o| assert!(o.borrow().is_none(), "end-of-unit observer did not run"));
    stderr
}

fn check_poi(file: &str, offset: u32) -> Check {
    let file = file.to_owned();
    Box::new(move |ast, sm, _| {
        let allocator = ast.symbols().get("allocator").unwrap();
        let mut specs = ast.decls.ids().filter_map(|d| {
            let decl = ast.decls.get(d);
            if decl.kind() != DeclKind::CXXRecord || decl.name().as_ident() != Some(allocator) {
                return None;
            }
            let (_, spec) = ast.spec_info(d)?;
            (ast.types.args(spec.args) == [TemplateArg::ty(QualType::INT)])
                .then_some(spec.point_of_instantiation)
        });
        let loc = specs.next().expect("allocator<int> was instantiated");
        assert!(specs.next().is_none());
        for loc in [sm.spelling_loc(loc), sm.expansion_loc(loc)] {
            let (actual_file, actual_offset) = sm.offset_of(loc).unwrap();
            assert_eq!((sm.file_name(actual_file), actual_offset), (file.as_str(), offset));
        }
    })
}

#[test]
fn observed_real_pch_artifacts() {
    let probe = std::env::var("WP_4646_ARTIFACTS").unwrap();
    let fixed = std::env::var_os("WP_4646_FIXED").is_some();
    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");
        for (mode, flag) in [("off", ""), ("refs", "-fkiln-written-refs"), ("keys", "-fkiln-written-ref-keys")] {
            let mut flags = vec!["-std=c++20", &compat_flag];
            if !flag.is_empty() { flags.push(flag); }
            for (shape, source) in [("warm", "already"), ("cold", "partial")] {
                let pch = format!("{probe}/matrix/old-{compat}-{mode}-{shape}.pch");
                let header = format!("{probe}/cases/{source}.h");
                let main = format!("{probe}/cases/pch-{shape}.cpp");
                let expected = if !fixed && mode == "off" { 313 } else { 254 };
                let args = vec!["-v", "-Xclang", "-fno-validate-pch", "-fsyntax-only", "-include-pch", pch.as_str(), main.as_str()];
                let stderr = kiln(&flags, &args, Some(check_poi(&header, expected)));
                let reason = if fixed { "snapshot not used: partial specialization argument ranges differ" } else { "snapshot matches; restoring it" };
                assert!(stderr.contains(reason), "{stderr}");
                println!("{compat} {mode} {shape} {reason}, point={expected}");
            }
        }
    }
}
