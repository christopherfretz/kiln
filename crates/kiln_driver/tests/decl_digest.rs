//! WP-4637: recording written references must preserve declaration facts.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use kiln_ast::Ast;
use kiln_ast::dump::AstNames;
use kiln_ast::ids::{ArgListId, DeclId, ExprId, TemplateParamListId};
use kiln_ast::types::{PrintOptions, TemplateArg, TypeNames, print_type, write_template_arg};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_source::{Loc, SourceManager};

const TEMPLATES: &str = r"
template<class T> struct Defaults { template<class U> struct Box {}; };
template<class T> struct S {
  template<class U, class = U, int N = sizeof(T),
           template<class> class Box = Defaults<T>::template Box>
  void f(U) {}
  template<class U, class V = T> struct Inner { V value; };
  template<class U> friend U reveal(S, U x) { return x; }
  int member() const { return sizeof(T); }
};
template<class T> struct S<T*> { int member() const { return sizeof(T); } };
template<class T> using Alias = S<T>;
extern template struct S<int>;
template struct S<long>;
template struct S<int*>;
static_assert(sizeof(S<long>::Inner<char>) == sizeof(long));
int use(Alias<int>& s) { s.f(3); return reveal(s, s.member()); }
";

const PARTIAL_ARGUMENT_RANGE: &str = include_str!("fixtures/partial_argument_range.hpp");

const DEPENDENT_ALIAS_REQUIRES: &str = r"
template<bool> struct Pick {
  template<class T, class> using Type = T;
};
template<> struct Pick<false> {
  template<class, class F> using Type = F;
};
template<bool B, class T, class F>
using Conditional = typename Pick<B>::template Type<T, F>;
template<class T> struct StaticSignature { using Type = int; };
template<class T> struct Signature { using Type = char; };
template<class Fn, class Op>
using Guide = typename Conditional<requires (Fn& f) { (void) f.operator(); },
                                   StaticSignature<Op>, Signature<Op>>::Type;
template<class Fn> struct Function {};
template<class Fn, class Sig = Guide<Fn, decltype(&Fn::operator())>>
Function(Fn) -> Function<Sig>;
";

const STD_HEADERS: &str = r"
#include <vector>
#include <map>
#include <ranges>
#include <functional>
";

const CONCRETE_UNKEYED_ALIAS: &str = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct true_type { static constexpr bool value = true; };
struct false_type { static constexpr bool value = false; };
template<class...> using expand_to_true = true_type;
template<class... P> expand_to_true<enable_if_t<P::value>...> and_helper(int);
template<class...> false_type and_helper(...);
template<class... P> using And = decltype(and_helper<P...>(0));
template<class T> struct is_class : false_type {};
template<class T> struct Fancy { static constexpr bool value = T::nope; };
template<class P, enable_if_t<And<is_class<P>, Fancy<P>>::value, int> = 0>
void to_address(const P&);
template<class P> void to_address(P*);
typedef char *CharPtr;
void use(char *p, const char *q, CharPtr r) {
  to_address(p);
  to_address(p);
  to_address(q);
  to_address(r);
}
";

const DESTRUCTOR_WRITTEN_TYPES: &str = r"
struct Impl {
  using self_type = Impl;
  ~Impl() {}
};
template <typename T>
struct Expected {
  using error_type = Impl;
  Impl *get();
  ~Expected() { get()->~error_type(); }
};
namespace ns {
struct Node { ~Node() {} };
using NodeAlias = Node;
template <typename T> struct Wrap { ~Wrap() {} };
template <typename T> using WrapAlias = Wrap<T>;
using IntAlias = int;
}
using ns::IntAlias;
template <typename T> void destroy_t(T *p) { p->~T(); }
void use_dtors(Impl *ip, ns::Node *np, ns::Wrap<int> *wp, int *xp, Expected<int> *ep) {
  using namespace ns;
  Impl iv;
  ip->~Impl();
  ip->~self_type();
  np->ns::Node::~Node();
  np->ns::Node::~NodeAlias();
  wp->~WrapAlias<int>();
  iv.~decltype(iv)();
  xp->~IntAlias();
  destroy_t(ip);
  destroy_t(xp);
  ep->~Expected();
}
";

const DECLARATOR_EXTENTS: &str = r"
#define PASS(x) x
#define DECL_MP(id) void (Fn<typename T::X>::*id)(typename T::X);
template <class F> struct Fn {};
struct S1 { struct X {}; };
struct S2 { struct X {}; };
template <class T> struct Box {
  PASS(typename T::X) a;
  PASS(typename T::X) b;
  PASS(typename T::X) (*g)(PASS(typename T::X)), (*h)(PASS(typename T::X));
  Fn<void(typename T::X)> fn_spec;
  void (Fn<typename T::X>::*mp)(int), (Fn<typename T::X>::*mq)(typename T::X);
  void (Fn<typename T::X>::*arr[sizeof(typename T::X)])(typename T::X);
  auto (*tr)(typename T::X) noexcept(sizeof(typename T::X) > 0) -> typename T::X;
  decltype(static_cast<void(*)(typename T::X)>(nullptr)) (Fn<typename T::X>::*dm)(typename T::X);
  DECL_MP(m1)
  DECL_MP(m2)
};
template <class T> void cb_fn(void (*cb)(typename T::X), typename T::X) {}
Box<S1> b1;
Box<S2> b2;
void call_cb() {
  cb_fn<S1>(nullptr, {});
  cb_fn<S2>(nullptr, {});
}
";

// WP-4663: at compat 22 with `-fkiln-written-ref-keys`, `replay_alias_key_root`
// re-substitutes a sugared alias template with canonical arguments after the
// ordinary run bumped `decl_gen` on a winning overload. Failed function
// template specializations from the ordinary run must be reused by
// `probe_function_spec_memo` so no duplicate `INVALID` specialization is
// created.
const REPLAY_FAILED_DEDUCTION: &str = r"
struct TrueType { static constexpr bool value = true; };
struct FalseType { static constexpr bool value = false; };
template<bool> struct EnableIf {};
template<> struct EnableIf<true> { using type = int; };
template<class...> using ExpandTrue = TrueType;
template<class... Pred>
ExpandTrue<typename EnableIf<Pred::value>::type...> and_helper(int);
template<class...> FalseType and_helper(...);
template<class... Pred> using And = decltype(and_helper<Pred...>(0));

template<class T> struct IsClass : FalseType {};
template<class T> struct IsFancy : FalseType {};
using CharPtr = char *;
using ResAlias = And<IsClass<CharPtr>, IsFancy<CharPtr>>;
";

type Position = Option<(String, u32)>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Site {
    spelling: Position,
    expansion: Position,
}

/// Names include the scope and, for functions, the signature. Add the
/// written location and own specialization arguments to distinguish redecls
/// and instances. Multiplicity is retained where these still coincide.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct DeclKey {
    kind: String,
    name: String,
    location: Site,
    specialization_args: Option<Vec<String>>,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct SpecializationFacts {
    kind: String,
    template: DeclKey,
    from: DeclKey,
    args: Vec<String>,
    from_args: Option<Vec<String>>,
    print_args: Vec<String>,
    point_of_instantiation: Site,
    defaulted: u64,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct DeclFacts {
    flags: u8,
    context: Option<DeclKey>,
    instantiated_from: Option<DeclKey>,
    ty: Option<(String, String)>,
    template_default: Option<String>,
    template_parm: Option<String>,
    template_info: Option<String>,
    spec_info: Option<SpecializationFacts>,
    member_spec_info: Option<String>,
}

type DeclDigest = BTreeMap<DeclKey, Vec<DeclFacts>>;

fn position(sm: &SourceManager, loc: Loc) -> Position {
    sm.offset_of(loc).map(|(file, offset)| (sm.file_name(file).to_owned(), offset))
}

fn site(sm: &SourceManager, loc: Loc) -> Site {
    Site {
        spelling: position(sm, sm.spelling_loc(loc)),
        expansion: position(sm, sm.expansion_loc(loc)),
    }
}

fn template_arg(ast: &Ast, names: &AstNames<'_>, arg: TemplateArg) -> String {
    let mut text = format!("{:?} ", arg.kind());
    write_template_arg(&ast.types, names, arg, &mut text);
    text
}

fn arguments(ast: &Ast, names: &AstNames<'_>, args: ArgListId) -> Vec<String> {
    ast.types.args(args).iter().map(|&arg| template_arg(ast, names, arg)).collect()
}

fn expression(names: &AstNames<'_>, expr: ExprId) -> String {
    let mut text = String::new();
    names.write_expr(expr, &mut text);
    text
}

fn decl_digest(fe: &FrontEnd<'_, '_>) -> DeclDigest {
    let ast = fe.ast;
    let sm = fe.sm;
    let names = AstNames::for_keys(ast, sm);
    let keys: HashMap<_, _> = ast
        .decls
        .ids()
        .map(|d| {
            let node = ast.decls.get(d);
            let args = ast
                .spec_info(d)
                .map(|(_, spec)| spec.args)
                .or_else(|| ast.partial_spec_info(d).map(|(_, partial)| partial.canonical));
            let key = DeclKey {
                kind: format!("{:?}", node.kind()),
                name: names.decl_key(d),
                location: site(sm, node.loc()),
                specialization_args: args.map(|args| arguments(ast, &names, args)),
            };
            (d, key)
        })
        .collect();
    let params = |id: TemplateParamListId| {
        let p = ast.templates.param_list(id);
        let params: Vec<_> = ast.lists.iter::<DeclId>(p.params).map(|d| &keys[&d]).collect();
        (p.depth, params, p.requires.map(|expr| expression(&names, expr)))
    };
    let mut digest = DeclDigest::new();
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        let facts = DeclFacts {
            flags: node.flags().bits(),
            context: node.ctx().map(|id| keys[&id].clone()),
            instantiated_from: ast.instantiated_from(d).map(|id| keys[&id].clone()),
            ty: node.ty().map(|ty| {
                (names.type_key(ty), print_type(&ast.types, &names, ty, PrintOptions::SUGARED))
            }),
            template_default: ast.templates.defaults.get(d).map(|&arg| template_arg(ast, &names, arg)),
            template_parm: ast.template_parm(d).map(|p| {
                let constraint = p.constraint.map(|expr| expression(&names, expr));
                let nested = p.params.map(params);
                format!(
                    "depth={} index={} pack={} typename={} kind={:?} constraint={constraint:?} parameters={nested:?}",
                    p.depth, p.index, p.pack, p.typename_kw, p.ttp_kind,
                )
            }),
            template_info: ast.template_info(d).map(|t| {
                let pattern = t.pattern.map(|id| &keys[&id]);
                let constraint = t.constraint.map(|expr| expression(&names, expr));
                format!("pattern={pattern:?} parameters={:?} constraint={constraint:?}", params(t.params))
            }),
            spec_info: ast.spec_info(d).map(|(_, s)| SpecializationFacts {
                kind: format!("{:?}", s.kind),
                template: keys[&s.template].clone(),
                from: keys[&s.from].clone(),
                args: arguments(ast, &names, s.args),
                from_args: s.from_args.map(|args| arguments(ast, &names, args)),
                print_args: arguments(ast, &names, s.print_args),
                point_of_instantiation: site(sm, s.point_of_instantiation),
                defaulted: s.defaulted,
            }),
            member_spec_info: ast.member_spec_info(d).map(|(_, s)| {
                let poi = site(sm, s.point_of_instantiation);
                format!("kind={:?} from={:?} poi={poi:?}", s.kind, keys[&s.instantiated_from])
            }),
        };
        digest.entry(keys[&d].clone()).or_default().push(facts);
    }
    for rows in digest.values_mut() {
        rows.sort_unstable();
    }
    digest
}

fn observe_with(path: &Path, std: &str, stdlib: &str, compat: u32, mode: &str) -> DeclDigest {
    let mut args = vec![
        "-fsyntax-only".to_owned(),
        format!("-std={std}"),
        format!("-stdlib={stdlib}"),
        "-fkiln-decl-extents".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    if !mode.is_empty() {
        args.push(mode.to_owned());
    }
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        assert_eq!(fe.ast.written_refs.is_on(), !mode.is_empty());
        assert_eq!(fe.ast.written_refs.subst_keys_on(), mode == "-fkiln-written-ref-keys");
        decl_digest(fe)
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{args:?}: {:?}", report.first_error);
    report.value.unwrap()
}

fn observe(path: &Path, compat: u32, mode: &str) -> DeclDigest {
    observe_with(path, "c++20", "libstdc++", compat, mode)
}

fn assert_digest_matches(file: &str, label: &str, baseline: &DeclDigest, observed: &DeclDigest) {
    let mut diffs = Vec::new();
    for (key, expected) in baseline {
        let actual = observed.get(key);
        if actual != Some(expected) {
            let act_len = actual.map_or(0, Vec::len);
            diffs.push(format!(
                "  MISMATCH {key:?}: observed={act_len} vs baseline={}",
                expected.len()
            ));
        }
    }
    for (key, actual) in observed {
        if !baseline.contains_key(key) {
            diffs.push(format!("  EXTRA {key:?}: observed={}", actual.len()));
        }
    }
    assert!(diffs.is_empty(), "{file} {label}: {} diffs:\n{}", diffs.len(), diffs.join("\n"));
}

#[test]
fn declaration_digest_is_independent_of_written_reference_recording() {
    let dir = scratch::scratch("decl-digest");
    for (file, source) in [
        ("templates.cpp", TEMPLATES),
        ("partial-argument-range.cpp", PARTIAL_ARGUMENT_RANGE),
        ("dependent-alias-requires.cpp", DEPENDENT_ALIAS_REQUIRES),
        ("concrete-unkeyed-alias.cpp", CONCRETE_UNKEYED_ALIAS),
        ("destructor-written-types.cpp", DESTRUCTOR_WRITTEN_TYPES),
        ("declarator-extents.cpp", DECLARATOR_EXTENTS),
        ("replay-failed-deduction.cpp", REPLAY_FAILED_DEDUCTION),
        ("std-headers.cpp", STD_HEADERS),
    ] {
        let path = dir.join(file);
        std::fs::write(&path, source).unwrap();
        for compat in [19, 22] {
            let baseline = observe(&path, compat, "");
            for mode in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
                let observed = observe(&path, compat, mode);
                assert_digest_matches(
                    file,
                    &format!("compat {compat} {mode}"),
                    &baseline,
                    &observed,
                );
            }
        }
    }
}

#[test]
fn declaration_digest_is_independent_of_written_reference_recording_libcxx() {
    let dir = scratch::scratch("decl-digest-libcxx");
    let probe = dir.join("probe.cpp");
    std::fs::write(&probe, "#include <type_traits>\n").unwrap();
    let probe_ok = run_front_end(
        "kiln++",
        &[
            "-fsyntax-only".to_owned(),
            "-std=c++20".to_owned(),
            "-stdlib=libc++".to_owned(),
            probe.to_str().unwrap().to_owned(),
        ],
        FrontEndOptions::default(),
        |_| (),
    )
    .is_ok_and(|r| r.errors == 0);
    if !probe_ok {
        return;
    }
    let path = dir.join("std-headers.cpp");
    std::fs::write(&path, STD_HEADERS).unwrap();
    for std in ["c++20", "c++23"] {
        let baseline = observe_with(&path, std, "libc++", 22, "");
        for mode in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
            let observed = observe_with(&path, std, "libc++", 22, mode);
            assert_digest_matches(
                "std-headers.cpp",
                &format!("libc++ {std} compat 22 {mode}"),
                &baseline,
                &observed,
            );
        }
    }
}

fn libcxx_available() -> bool {
    Path::new("/usr/include/c++/v1/type_traits").is_file()
        || Path::new("/usr/lib/llvm-19/include/c++/v1/type_traits").is_file()
        || Path::new("/usr/lib/llvm-22/include/c++/v1/type_traits").is_file()
}

#[test]
fn libcxx_declaration_digest_is_independent_of_written_reference_recording() {
    if !libcxx_available() {
        eprintln!(
            "SKIP libcxx_declaration_digest_is_independent_of_written_reference_recording: libc++ headers not installed"
        );
        return;
    }
    let dir = scratch::scratch("decl-digest-libcxx");
    let path = dir.join("libcxx-headers.cpp");
    std::fs::write(
        &path,
        "#include <algorithm>\n#include <functional>\n#include <memory>\n#include <optional>\n#include <ranges>\n#include <string>\n#include <tuple>\n#include <type_traits>\n#include <variant>\n#include <vector>\n",
    )
    .unwrap();
    let observe_libcxx = |compat: u32, mode: &str| -> DeclDigest {
        let mut args = vec![
            "-fsyntax-only".to_owned(),
            "-std=c++20".to_owned(),
            "-stdlib=libc++".to_owned(),
            "-fkiln-decl-extents".to_owned(),
            format!("-fclang-compat={compat}"),
            path.to_str().unwrap().to_owned(),
        ];
        if !mode.is_empty() {
            args.push(mode.to_owned());
        }
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            assert_eq!(fe.ast.written_refs.is_on(), !mode.is_empty());
            assert_eq!(fe.ast.written_refs.subst_keys_on(), mode == "-fkiln-written-ref-keys");
            decl_digest(fe)
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{args:?}: {:?}", report.first_error);
        report.value.unwrap()
    };
    for compat in [19, 22] {
        let baseline = observe_libcxx(compat, "");
        for mode in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
            let observed = observe_libcxx(compat, mode);
            for (key, expected) in &baseline {
                let actual = observed.get(key);
                assert_eq!(actual, Some(expected), "libcxx compat {compat} {mode}: {key:?}");
            }
            assert_eq!(baseline.len(), observed.len(), "libcxx compat {compat} {mode}");
        }
    }
}
