//! Selection coverage across redeclarations ([temp.over.link], [temp.res.general]).
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Output};

use scratch::scratch;

const TWINS: &str = "namespace legacy {
struct X {};
constexpr bool operator==(X, X) { return true; }
template<class T> bool test(T) requires (T{} == T{});
template<class T> bool test(T) requires (T{} == T{}) { return true; }
#ifdef INSTANTIATE
bool b = test(X{});
#endif
}
";

fn kiln(dir: &Path, args: &[&str]) -> Output {
    Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .arg("-std=c++20")
        .args(args)
        .output()
        .unwrap()
}

fn section(output: &str, position: &str) -> Vec<String> {
    let header = format!("coverage  {position}  ");
    output.lines().filter_map(|line| line.strip_prefix(&header).map(str::to_owned)).collect()
}

#[test]
fn requires_clause_twins_share_satisfaction_rows() {
    let dir = scratch("selection-coverage-twins");
    std::fs::write(dir.join("twins.cpp"), TWINS).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (options, rows) in [(&[][..], 0), (&["-DINSTANTIATE"][..], 2)] {
            let mut args =
                vec![compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "twins.cpp"];
            args.extend_from_slice(options);
            let out = kiln(&dir, &args);
            assert!(
                out.status.success(),
                "{compat} {options:?}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            for (site, twin) in [("4:46", "5:46"), ("5:46", "4:46")] {
                assert_eq!(
                    section(&dump, site),
                    [format!("complete part=Constraint[0] twins={twin} rows={rows}")],
                    "{compat} {options:?}\n{dump}"
                );
            }
        }
    }
}

#[test]
fn changing_the_definition_time_found_set_opens_both_copies() {
    let dir = scratch("selection-coverage-found-set");
    std::fs::write(
        dir.join("found.cpp"),
        "long pick(long);\n\
         template<class T> auto sel(T t) -> decltype(pick(t));\n\
         int pick(int);\n\
         template<class T> auto sel(T t) -> decltype(pick(t)) { return pick(t); }\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "found.cpp"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for (site, twin) in [("2:45", "4:45"), ("4:45", "2:45")] {
            assert_eq!(
                section(&dump, site),
                [format!("incomplete(open-group(found@{twin}))")],
                "{compat}\n{dump}"
            );
        }
    }
}
