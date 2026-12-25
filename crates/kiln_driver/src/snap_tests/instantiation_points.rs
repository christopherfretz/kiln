//! WP-5763: where the AST says a specialization was first needed
//! (`point_of_instantiation`), beside the candidates a call's row lists
//! (spec/ast.md §18.13.11): from text, a precompiled header, a module image
//! and a replayed module.

use kiln_ast::decl::DeclKind;

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;

/// Every template has one specialization or member instance, so its name
/// says which one is meant.
const SOURCE: &str = "\
template <class T> struct Converted { char c[sizeof(T)]; };
template <class T> struct Defaulted { char c[sizeof(T)]; };
template <class T> struct Signature { char c[sizeof(T)]; };
template <class T> struct Declared { char c[sizeof(T)]; };
template <class T> struct Plain { char c[sizeof(T)]; };
template <class T> int variable = sizeof(T);
template <class T> struct Holder { static int member; };
template <class T> int Holder<T>::member = sizeof(T);
int touch(...);
int weigh(...);
int size(...);
int late(...);
namespace n {
struct E { int v; };
int touch(const Converted<int> &);
template <class T, int = sizeof(Defaulted<T>)> int weigh(const T &);
template <class T> auto size(const T &) -> decltype(sizeof(Signature<T>));
int late(const Declared<int> &);
}
extern template struct Declared<int>;
Converted<int> *named;
int a = sizeof(touch(n::E{}));
int b = sizeof(weigh(n::E{}));
int c = sizeof(size(n::E{}));
int d = sizeof(late(n::E{}));
int e = sizeof(Plain<int>) + sizeof(Converted<int>);
int *f = &variable<int>;
int *g = &Holder<int>::member;
";

fn kiln(flags: &[&str], args: &[&str], check: Option<Check>) -> String {
    let args = flags.iter().chain(args).map(|s| (*s).to_owned()).collect::<Vec<_>>();
    OBSERVER.with(|o| *o.borrow_mut() = check);
    let capture = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(capture.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let code = crate::run_as("kiln++", &args, io);
    let stderr = capture.text();
    assert_eq!(code, 0, "kiln++ {args:?}\n{stderr}");
    OBSERVER.with(|o| assert!(o.borrow().is_none(), "end-of-unit observer did not run"));
    stderr
}

/// The specializations of the templates of `SOURCE`, each with the line of
/// its point of instantiation in `file`.
fn points(expected: &'static [(&'static str, Option<u32>)], file: &str, how: &str) -> Check {
    let (file, how) = (file.to_owned(), how.to_owned());
    Box::new(move |ast, sm, _| {
        let mut found = Vec::new();
        for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
            let at = match (ast.spec_info(d), ast.member_spec_info(d)) {
                (Some((_, s)), _) => s.point_of_instantiation,
                (_, Some((_, m))) => m.point_of_instantiation,
                _ => continue,
            };
            let decl = ast.decls.get(d);
            let Some(name) = decl.name().as_ident().map(|s| ast.symbols().as_str(s)) else {
                continue;
            };
            if decl.kind() == DeclKind::Function || name == "c" {
                continue;
            }
            let line = at.is_valid().then(|| {
                let (f, offset) = sm.offset_of(at).unwrap();
                assert_eq!(sm.file_name(f), file, "{how}: {name}");
                let text = std::fs::read_to_string(&file).unwrap();
                text[..offset as usize].matches('\n').count() as u32 + 1
            });
            found.push((name.to_owned(), line));
        }
        found.sort();
        let expected: Vec<_> = expected.iter().map(|&(n, l)| (n.to_owned(), l)).collect();
        assert_eq!(found, expected, "{how}");
    })
}

/// The point of each specialization, for each way it reaches the compile.
///
/// Known gap: a class that a conversion of overload resolution completes
/// (`Converted`) has no point. The conversion passes no location, so a
/// consumer sees that the point is unknown, and not the call at line 22
/// clang names. When the conversions pass one, `None` becomes `Some(22)`.
///
/// A module image carries less: a static data member arrives without its
/// point, and a class only a default template argument of a candidate
/// completed (`Defaulted`) does not arrive at all.
#[test]
fn point_of_instantiation_by_what_first_needed_it() {
    // `Declared` has the point of the explicit instantiation declaration;
    // `named` (line 21) gives `Converted` none. A default template argument
    // and a signature are places in the candidate's template, not the call.
    const POINTS: &[(&str, Option<u32>)] = &[
        ("Converted", None),
        ("Declared", Some(20)),
        ("Defaulted", Some(16)),
        ("Holder", Some(28)),
        ("Plain", Some(26)),
        ("Signature", Some(17)),
        ("member", Some(28)),
        ("variable", Some(27)),
    ];
    const FROM_IMAGE: &[(&str, Option<u32>)] = &[
        ("Converted", None),
        ("Declared", Some(20)),
        ("Holder", Some(28)),
        ("Plain", Some(26)),
        ("Signature", Some(17)),
        ("member", None),
        ("variable", Some(27)),
    ];
    let dir = std::env::temp_dir().join(format!("kiln-snap-wp5763-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name| dir.join(name).into_os_string().into_string().unwrap();
    let (header, pch, user) = (path("p.h"), path("p.pch"), path("use-pch.cpp"));
    let (module, pcm, importer) = (path("t.cppm"), path("t.pcm"), path("use-bmi.cpp"));
    std::fs::write(&header, SOURCE).unwrap();
    std::fs::write(&user, "int z;\n").unwrap();
    // `export` before each variable the importer uses, on its own line, so
    // that the lines are those of `SOURCE`.
    let interface = SOURCE.replace("\nint *", "\nexport int *");
    let interface = ["a", "b", "c", "d", "e"]
        .iter()
        .fold(interface, |s, v| s.replace(&format!("\nint {v} ="), &format!("\nexport int {v} =")));
    std::fs::write(&module, format!("export module t; {interface}")).unwrap();
    std::fs::write(&importer, "import t;\nint z = a + b + c + d + e + *f + *g;\n").unwrap();
    let module_file = format!("-fmodule-file=t={pcm}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let flags = ["-std=c++20", compat, "-fkiln-written-refs"];
        let text = ["-fsyntax-only", "-x", "c++", &header];
        kiln(&flags, &text, Some(points(POINTS, &header, "text")));
        kiln(&flags, &["-x", "c++-header", &header, "-o", &pch], None);
        let stderr = kiln(
            &flags,
            &["-v", "-fsyntax-only", "-include-pch", &pch, &user],
            Some(points(POINTS, &header, "precompiled header")),
        );
        assert!(stderr.contains("snapshot matches; restoring it"), "{stderr}");
        for (image, from_image) in [("-fkiln-bmi-image", true), ("-fno-kiln-bmi-image", false)] {
            kiln(&flags, &[image, "--precompile", &module, "-o", &pcm], None);
            let expected = if from_image { FROM_IMAGE } else { POINTS };
            let stderr = kiln(
                &flags,
                &["-v", "-fsyntax-only", image, &module_file, &importer],
                Some(points(expected, &module, &format!("module, image {from_image}"))),
            );
            assert_eq!(
                stderr.contains("imported 't' from its declaration image"),
                from_image,
                "{stderr}"
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
