//! WP-5342. [class.static.data], [basic.def]/2 and [temp.inst]/7.
//! An instantiation of the member template can select its out-of-line
//! definition even though the concrete declaration is listed in the class.

use super::{
    Always, Command, Elsewhere, Emission, OnUse, Path, V, linkage_names, nm, parse, row, run,
    scratch,
};
use kiln_driver::linkage_names::LinkageKind;

const SOURCE: &str = include_str!("member_variables.cpp");
const IMPLICIT: Emission = Emission::OnUse(OnUse::ImplicitInstantiation);
const EXTERNAL: Emission = Emission::Elsewhere(Elsewhere::NoDefinition);

fn states() -> [(&'static str, Emission, char); 14] {
    [
        ("_ZN2SM1nIiEE", IMPLICIT, 'V'),
        ("_ZN4Zero1nIiEE", IMPLICIT, 'V'),
        ("_ZN4Late1nIiEE", IMPLICIT, 'V'),
        ("_ZN7Dynamic1nIiEE", Emission::Always(Always::Retained), 'V'),
        // [temp.explicit] distinguishes a request from its extern declaration.
        ("_ZN2SM1nIlEE", Emission::Always(Always::WeakOdr), 'V'),
        ("_ZN2SM1nIcEE", Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration), 'U'),
        // [temp.expl.spec]/14: only the initialized specialization defines storage.
        ("_ZN2SM1nIsEE", Emission::Always(Always::Strong), 'D'),
        ("_ZN2SM1nIfEE", EXTERNAL, 'U'),
        ("_ZN4Decl1nIiEE", EXTERNAL, 'U'),
        ("_ZN5Const1nIiEE", EXTERNAL, 'U'),
        // [basic.def]/2, [class.static.data]. The out-of-class partial
        // defines storage even without an initializer.
        ("_ZN7Partial1nIPiEE", IMPLICIT, 'V'),
        // [temp.spec.partial.member]. CT first declares the partial outside
        // the class. CD also declares it in the class.
        ("_ZN2CTIiE1mIPlEE", IMPLICIT, 'V'),
        ("_ZN2CDIiE1mIPlEE", IMPLICIT, 'V'),
        ("_ZN8Selected1nIPiEE", IMPLICIT, 'V'),
    ]
}

fn compare_object(path: &Path, compat: u32, native: bool) {
    let cc = if native { format!("clang++-{compat}") } else { env!("CARGO_BIN_EXE_kiln").into() };
    if native && Command::new(&cc).arg("--version").output().is_err() {
        return;
    }
    let compile = |args: &[&str], out: &Path| {
        let mut cmd = Command::new(&cc);
        if !native {
            cmd.arg(format!("-fclang-compat={compat}"));
        }
        run(cmd.arg("-std=c++20").args(args).arg(path).arg("-o").arg(out));
    };
    let obj = path.with_extension("o");
    let ll = path.with_extension("ll");
    compile(&["-c"], &obj);
    compile(&["-S", "-emit-llvm"], &ll);
    let actual = nm(&obj);
    let ir = std::fs::read_to_string(ll).unwrap();
    for (name, state, binding) in states() {
        // Clang 19/22 leave Partial and CT undefined, but emit CD's
        // in-class-declared partial. Kiln emits all three.
        let (state, binding) =
            if native && matches!(name, "_ZN7Partial1nIPiEE" | "_ZN2CTIiE1mIPlEE") {
                (EXTERNAL, 'U')
            } else {
                (state, binding)
            };
        assert_eq!(actual.get(name), Some(&binding), "{cc} {name}");
        let start = format!("@{name} = ");
        let line = ir.lines().find(|s| s.starts_with(&start)).unwrap();
        let linkage = match state {
            Emission::Always(Always::WeakOdr) => "weak_odr",
            Emission::Always(Always::Strong) => "global",
            Emission::Elsewhere(_) if name == "_ZN5Const1nIiEE" => "available_externally",
            Emission::Elsewhere(_) => "external",
            _ => "linkonce_odr",
        };
        assert!(line.split_whitespace().any(|word| word == linkage), "{cc} {line}");
    }
    assert_eq!(actual.get("_ZGVN7Dynamic1nIiEE"), Some(&'V'));
    for name in ["_ZN2UE1nIiEE", "_ZGVN2UE1nIiEE", "_ZN2UZ1nIiEE"] {
        assert!(!actual.contains_key(name) && !ir.contains(name), "{cc} {name}");
    }
}

#[test]
fn static_member_variable_template_providers() {
    let dir = scratch::scratch("member-variable-template");
    let path = dir.join("members.cpp");
    std::fs::write(&path, SOURCE).unwrap();
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        for (name, state, binding) in states() {
            let entity = tu
                .entities
                .iter()
                .find(|e| {
                    e.symbols
                        .as_ref()
                        .is_ok_and(|symbols| symbols.iter().any(|s| s.name.as_ref() == name))
                })
                .unwrap_or_else(|| panic!("missing {name}: {tu:?}"));
            assert_eq!(entity.kind, LinkageKind::StaticMember);
            assert_eq!(entity.emission, state, "{name}");
            assert_eq!(entity.defined_here, binding != 'U', "{name}");
            assert_eq!(entity.provider.is_some(), binding != 'U', "{name}");
            let pattern = match name {
                "_ZN2SM1nIiEE" => Some(("SM::", "n = 4;")),
                "_ZN7Partial1nIPiEE" => Some(("Partial::", "n<T*>;")),
                "_ZN2CTIiE1mIPlEE" => Some(("CT<U>::", "m<T*>;")),
                "_ZN2CDIiE1mIPlEE" => Some(("CD<U>::", "m<T*>;")),
                _ => None,
            };
            if let Some((owner, member)) = pattern {
                assert_eq!(entity.definition, entity.provider);
                let loc = entity.provider.as_ref().unwrap();
                let expected = SOURCE.find(&format!("{owner}{member}")).unwrap() + owner.len();
                assert_eq!(loc.offset as usize, expected, "{name}");
            }
            let symbols = entity.symbols.as_deref().unwrap();
            for symbol in symbols {
                assert_eq!(symbol.emission, state, "{name}");
            }
            assert_eq!(symbols.iter().any(|s| s.variant == V::Guard), name == "_ZN7Dynamic1nIiEE");
        }
        compare_object(&path, compat, true);
        compare_object(&path, compat, false);
    }
}

fn unevaluated_member(qualified: &str, name: &str) {
    let dir = scratch::scratch("unevaluated-member-variable");
    let path = dir.join("members.cpp");
    std::fs::write(&path, SOURCE).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, None, &[], |fe| {
            let tu = linkage_names(fe, None);
            let entity = row(&tu, qualified);
            assert_eq!(entity.kind, LinkageKind::StaticMember);
            assert_eq!(entity.emission, EXTERNAL, "{name}");
            assert!(!entity.defined_here);
            assert!(entity.definition.is_none() && entity.provider.is_none());
            assert!(!fe.ast.is_var_definition(entity.decl));
            let symbols = entity.symbols.as_deref().unwrap();
            assert_eq!(symbols.len(), 1);
            assert_eq!(symbols[0].name.as_ref(), name);
            assert_eq!(symbols[0].emission, EXTERNAL);
        });
    }
}

/// [expr.sizeof], [temp.inst]. The call in the pattern is never instantiated.
#[test]
fn sizeof_does_not_instantiate_dynamic_initializer() {
    unevaluated_member("UE::n", "_ZN2UE1nIiEE");
}

/// [dcl.type.decltype], [temp.inst]. Even a literal initializer is deferred.
#[test]
fn decltype_does_not_instantiate_constant_initializer() {
    unevaluated_member("UZ::n", "_ZN2UZ1nIiEE");
}

/// WP-5674. [temp.inst]/7. A specialization that is only named has no
/// definition, whatever its destructor and attributes. The object agrees.
#[test]
fn naming_a_variable_template_specialization_defines_nothing() {
    const NAMED: &str = "struct P { P(int); ~P(); int id; };
template<class T> P plain = P(1);
template<class T> inline P inl = P(1);
template<class T> thread_local P tls = P(1);
template<class T> [[gnu::used]] int kept = 1;
struct M { template<class T> static inline P in = P(1); };
unsigned long size = sizeof(plain<int>) + sizeof(inl<int>) + sizeof(tls<int>) + sizeof(kept<int>) + sizeof(M::in<int>);
struct C { C(); int id; };
template<class T> T object;
template<class T> T array[2];
template<class T> T reference;
template<class T> T constant;
template<class T> [[gnu::used]] T raw;
unsigned long uninitialized = sizeof(object<C>) + sizeof(array<C>) + sizeof(reference<int &>) + sizeof(constant<const int>) + sizeof(raw<int>);
struct N { N(int); };
struct B { B() = default; B(int = 0); int id; };
struct Aggregate { int id; };
struct Empty {};
template<class T> T no_default;
template<class T> T two_defaults;
template<class T> extern int late;
template<class T> Aggregate aggregate;
template<class T> T empty;
unsigned long more = sizeof(no_default<N>) + sizeof(two_defaults<B>) + sizeof(late<int>) + sizeof(aggregate<int>) + sizeof(empty<const Empty>);
template<class T> int late = 3;
template<class T> P used = P(1);
int use() { return sizeof(used<int>) + used<int>.id; }
";
    let dir = scratch::scratch("named-variable-template");
    let path = dir.join("named.cpp");
    std::fs::write(&path, NAMED).unwrap();
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        // Those after `M::in` and `late` have no initializer; their
        // definitions would construct the object or be errors.
        let external = [
            "plain",
            "inl",
            "tls",
            "kept",
            "M::in",
            "late",
            "object",
            "array",
            "reference",
            "constant",
            "no_default",
            "two_defaults",
        ];
        for name in external {
            let entity = row(&tu, name);
            assert_eq!(entity.emission, EXTERNAL, "{name}");
            assert!(!entity.defined_here && entity.definition.is_none(), "{name}");
            // A thread-local's wrapper is the user's own, whoever defines it.
            assert!(
                entity
                    .symbols
                    .iter()
                    .flatten()
                    .all(|s| s.variant == V::TlsWrapper || !s.defined_here),
                "{name}"
            );
        }
        // Zero-initialized storage is the whole definition of these, but
        // naming one does not retain it, nor does the object have it.
        for name in ["raw", "aggregate", "empty"] {
            let entity = row(&tu, name);
            assert_eq!(entity.emission, Emission::OnUse(OnUse::ImplicitInstantiation), "{name}");
        }
        let used = row(&tu, "used");
        assert_eq!(used.emission, Emission::Always(Always::Retained));
        assert!(used.defined_here);
        let obj = path.with_extension("o");
        run(Command::new(env!("CARGO_BIN_EXE_kiln"))
            .arg(format!("-fclang-compat={compat}"))
            .args(["-std=c++20", "-c"])
            .arg(&path)
            .arg("-o")
            .arg(&obj));
        let actual = nm(&obj);
        assert_eq!(actual.get("_Z4usedIiE"), Some(&'V'));
        for name in ["_Z5plainIiE", "_Z3inlIiE", "_Z3tlsIiE", "_Z4keptIiE", "_ZN1M2inIiEE"]
            .into_iter()
            .chain([
                "_Z6objectI1CE",
                "_Z5arrayI1CE",
                "_Z9referenceIRiE",
                "_Z8constantIKiE",
                "_Z3rawIiE",
                "_Z10no_defaultI1NE",
                "_Z12two_defaultsI1BE",
                "_Z4lateIiE",
                "_Z9aggregateIiE",
                "_Z5emptyIK5EmptyE",
            ])
        {
            assert!(!actual.contains_key(name), "{name}: {actual:?}");
        }
    }
}
