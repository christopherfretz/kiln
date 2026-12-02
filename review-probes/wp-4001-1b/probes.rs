
// ===================== rev1095 adversarial probes =====================

fn find_kind(u: &Unit, kind: DeclKind, name: &str, nth: usize) -> DeclId {
    let n = u.id(name);
    u.ast
        .decls
        .ids()
        .filter(|&d| u.ast.decls.get(d).kind() == kind && u.ast.decls.get(d).name() == n)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {kind:?} {name} #{nth}"))
}

enum Mv<'s> {
    /// (ns of decl, name, to ns)
    Decl(&'s str, &'s str, &'s str),
    /// (kind, name, nth, from ns, to ns)
    Kind(DeclKind, &'s str, usize, &'s str, &'s str),
}

fn probe(label: &str, src: &str, mv: &[Mv<'_>], as_if: Option<(bool, &[&str])>) -> String {
    let u = parse_raw(src, true);
    if !u.errors.is_empty() {
        return format!("{label}: P ILL-FORMED {:?}\n", u.errors);
    }
    let mut add = Vec::new();
    let mut remove = Vec::new();
    for m in mv {
        match *m {
            Mv::Decl(p, n, to) => {
                let d = u.decl(p, n);
                add.push((NsRef::Real(u.ns(to)), d));
                remove.push((NsRef::Real(u.ns(p)), d));
            }
            Mv::Kind(k, n, nth, from, to) => {
                let d = find_kind(&u, k, n, nth);
                add.push((NsRef::Real(u.ns(to)), d));
                remove.push((NsRef::Real(u.ns(from)), d));
            }
        }
    }
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let fv = match FriendView::new(&u.ast, &cf) {
        Ok(f) => f,
        Err(e) => return format!("{label}: VIEW ERR {e:?}\n"),
    };
    let syms = as_if.map(|(g, p)| u.as_if_syms(g, p));
    let mut out = String::new();
    for (i, fr) in u.friends().into_iter().enumerate() {
        let ai = syms.as_ref().map(|(g, p)| AsIf { global: *g, path: p });
        view_tally();
        let ans = fv.binding(fr, ai);
        let t = view_tally();
        let kb = t.iter().any(|&(k, _)| k == "+C:K-bases");
        let ans_s = match &ans {
            Ok(a) => format!("ANSWER {a:?}{}", if kb { " [+C:K-bases]" } else { "" }),
            Err(r) => format!("REFUSE {}", r.why),
        };
        let mut stats = FriendHarnessStats::default();
        let (mut arms, mut refusals) = (Tally::new(), Tally::new());
        let ai2 = syms.as_ref().map(|(g, p)| AsIf { global: *g, path: p });
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_friend_view_matches_move(
                &u,
                &cf,
                fr,
                ai2,
                &mut stats,
                &mut arms,
                &mut refusals,
            );
        }));
        let h = match res {
            Ok(()) => format!("harness ok {stats:?}"),
            Err(e) => {
                let msg = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_default();
                format!("HARNESS MISMATCH: {}", msg.lines().take(40).collect::<Vec<_>>().join("\n    "))
            }
        };
        let _ = writeln!(out, "{label} friend#{i}: {ans_s}\n    {h}");
    }
    out
}

#[test]
fn rev1095_probes() {
    let mut o = String::new();
    use DeclKind as K;

    // P1 nested base under moved Outer; B's base C rebinds to Y::C (has Tag).
    o += &probe(
        "P1 nested-base-rebind",
        "struct C {};
         typedef char Tag;
         namespace Y { struct C { typedef int Tag; }; void f(char); void f(int); }
         namespace A {
           struct Outer {
             struct B : C {};
             struct D : B { friend /*f1*/ void f(Tag); };
           };
         }",
        &[Mv::Decl("A", "Outer", "Y")],
        None,
    );
    // P1b same but base C of D directly (control)
    o += &probe(
        "P1b direct-base-rebind",
        "struct C {};
         typedef char Tag;
         namespace Y { struct C { typedef int Tag; }; void f(char); void f(int); }
         namespace A { struct D : C { friend /*f1*/ void f(Tag); }; }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    // P2 base via namespace using-declaration, moved D.
    o += &probe(
        "P2 using-shadow-base",
        "namespace M { struct B { typedef int Tag; }; }
         namespace N { struct B {}; }
         typedef char Tag;
         namespace A { using N::B; struct D : B { friend /*f1*/ void f(Tag); }; }
         namespace Y { using M::B; void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    // P2b base via namespace using-declaration, accepted control (Y sees same B).
    o += &probe(
        "P2b using-shadow-base-ok",
        "namespace N { struct B {}; }
         typedef char Tag;
         using N::B;
         namespace A { struct D : B { friend /*f1*/ void f(Tag); }; }
         namespace Y { void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    // P3 explicit specialization moved from a to b (b::F<int> gains Tag).
    o += &probe(
        "P3 expl-spec-moved",
        "namespace a { template<class T> struct F { }; }
         namespace b { template<class T> struct F { }; }
         typedef char Tag;
         namespace a { template<> struct F<int> { typedef int Tag; }; }
         namespace c { void f(char); void f(int); }
         namespace b { }
         namespace c { struct D : b::F<int> { friend /*f1*/ void f(Tag); }; }",
        &[Mv::Kind(K::ClassTemplateSpecialization, "F", 0, "a", "b")],
        None,
    );
    // P4 template forward-declared, partial forward-declared then defined.
    o += &probe(
        "P4 fwd-partial",
        "typedef char Tag;
         typedef double Arg;
         template <class T> struct F;
         template <class T> struct F { int u; };
         template <class T> struct F<T*>;
         template <class T> struct F<T*> { using Tag = int; };
         namespace A { struct It : F<Arg> { friend /*f1*/ void f(Tag); }; }
         namespace B { typedef int* Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "It", "B")],
        None,
    );
    // P5 explicit spec declared then defined.
    o += &probe(
        "P5 fwd-explicit",
        "typedef char Tag;
         typedef double Arg;
         template <class T> struct F { int u; };
         template <> struct F<int>;
         template <> struct F<int> { using Tag = int; };
         namespace A { struct It : F<Arg> { friend /*f1*/ void f(Tag); }; }
         namespace B { typedef int Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "It", "B")],
        None,
    );
    // P6 two levels: G<T> : F<T>, F partial has Tag.
    o += &probe(
        "P6 two-level-partial",
        "typedef char Tag;
         typedef double Arg;
         template <class T> struct F { int u; };
         template <class T> struct F<T*> { using Tag = int; };
         template <class T> struct G : F<T> { };
         namespace A { struct It : G<Arg> { friend /*f1*/ void f(Tag); }; }
         namespace B { typedef int* Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "It", "B")],
        None,
    );
    // P7 partial spec's own base holds Tag.
    o += &probe(
        "P7 partial-base",
        "typedef char Tag;
         typedef double Arg;
         struct Z { typedef int Tag; };
         template <class T> struct F { int u; };
         template <class T> struct F<T*> : private Z { };
         namespace A { struct It : F<Arg> { friend /*f1*/ void f(Tag); }; }
         namespace B { typedef int* Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "It", "B")],
        None,
    );
    // P8 member class template partial spec, moved Outer.
    o += &probe(
        "P8 member-tmpl-partial",
        "typedef char Tag;
         typedef double Arg;
         namespace A { struct Outer {
             template<class T> struct In { int u; };
             template<class T> struct In<T*> { using Tag = int; };
             struct D : In<Arg> { friend /*f1*/ void f(Tag); };
         }; }
         namespace B { typedef int* Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "Outer", "B")],
        None,
    );
    // P9 in-class explicit specialization of member template.
    o += &probe(
        "P9 member-tmpl-explicit-inclass",
        "typedef char Tag;
         typedef double Arg;
         namespace A { struct Outer {
             template<class T> struct In { int u; };
             template<> struct In<int> { using Tag = int; };
             struct D : In<Arg> { friend /*f1*/ void f(Tag); };
         }; }
         namespace B { typedef int Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "Outer", "B")],
        None,
    );
    // P10 diamond virtual private/protected, spec chosen by Arg at bottom.
    o += &probe(
        "P10 diamond-virtual",
        "typedef char Tag;
         typedef double Arg;
         template <class T> struct V { int u; };
         template <class T> struct V<T*> { using Tag = int; };
         template <class T> struct L : virtual V<T> {};
         template <class T> struct R : virtual V<T> {};
         namespace A { struct D : private L<Arg>, protected R<Arg> { friend /*f1*/ void f(Tag); }; }
         namespace B { typedef int* Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    // P10b diamond with no Tag anywhere: should answer correctly.
    o += &probe(
        "P10b diamond-clean",
        "typedef char Tag;
         struct V { int u; };
         struct L : virtual V {};
         struct R : virtual V {};
         namespace A { struct D : private L, protected R, V2_dummy_never {}; }
         namespace B { void f(char); void f(int); }",
        &[],
        None,
    );
    o += &probe(
        "P10c diamond-clean",
        "typedef char Tag;
         struct V { int u; };
         struct L : virtual V {};
         struct R : virtual V {};
         namespace A { struct D : private L, protected R { friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    // P11 typedef / alias-template / decltype bases.
    o += &probe(
        "P11a typedef-base",
        "typedef char Tag; struct C {}; typedef C CT;
         namespace A { struct D : CT { friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P11b alias-tmpl-base",
        "typedef char Tag; template<class T> struct C {}; template<class T> using CA = C<T>;
         namespace A { struct D : CA<int> { friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P11c decltype-base",
        "typedef char Tag; struct C {}; C c;
         namespace A { struct D : decltype(c) { friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    // P12 dependent bases in the pattern.
    o += &probe(
        "P12a crtp-dep-T",
        "typedef char Tag; struct E { typedef int Tag; };
         template<class X> struct Fac : X {};
         namespace A { struct D : Fac<E> { friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P12b dep-member-base",
        "typedef char Tag; struct E { struct base_t { typedef int Tag; }; };
         template<class X> struct Fac : X::base_t {};
         namespace A { struct D : Fac<E> { friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P12c dep-using",
        "typedef char Tag; struct E { typedef int Tag; };
         template<class X> struct Fac : E { using typename X::Tag; };
         namespace A { struct D : Fac<E> { friend /*f1*/ void f(int); }; }
         namespace B { void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    // P13 using-enum / inheriting ctor in D.
    o += &probe(
        "P13a using-enum-in-D",
        "typedef char Tag; struct C {}; namespace Q { enum class Ev { Tag }; }
         namespace A { struct D : C { using enum Q::Ev; friend /*f1*/ void f(struct Tag2*); }; }
         namespace B { void f(char); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P13b inheriting-ctor",
        "typedef char Tag; struct C { C(int); };
         namespace A { struct D : C { using C::C; friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P13c using-B-f",
        "typedef char Tag; struct C { void g(); typedef int Tag; };
         namespace A { struct D : C { using C::Tag; friend /*f1*/ void f(Tag); }; }
         namespace B { void f(char); void f(int); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    // P14 hidden friend operator== in base, both moved (merge with carried friend).
    o += &probe(
        "P14a op== both moved",
        "namespace A {
           struct B { friend bool operator==(const B&, const B&); };
           typedef B BB;
           struct D : B { friend /*f1*/ bool operator==(const BB&, const BB&); };
         }
         namespace Y { typedef A::B BB; }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    o += &probe(
        "P14b op== D moved",
        "namespace A {
           struct B { friend bool operator==(const B&, const B&); };
           struct D : B { friend /*f1*/ bool operator==(const A::B&, const A::B&); };
         }
         namespace Y { }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    o += &probe(
        "P14c op== B moved D kept",
        "namespace A {
           struct B { friend bool operator==(const B&, const B&); };
         }
         namespace A {
           struct D : ::A::B { friend /*f1*/ bool operator==(const ::A::B&, const ::A::B&); };
         }
         namespace Y { }",
        &[Mv::Decl("A", "B", "Y")],
        None,
    );
    o += &probe(
        "P14d op== B,BB,D moved (merge)",
        "namespace A {
           struct B { friend bool operator==(const B&, const B&); };
           typedef B BB;
           struct D : B { friend /*f1*/ bool operator==(const BB&, const BB&); };
         }
         namespace Y { }",
        &[Mv::Decl("A", "B", "Y"), Mv::Decl("A", "BB", "Y"), Mv::Decl("A", "D", "Y")],
        None,
    );
    o += &probe(
        "P14e op== D moved, qualified",
        "namespace A {
           struct B { friend bool operator==(const B&, const B&); };
           struct D : ::A::B { friend /*f1*/ bool operator==(const ::A::B&, const ::A::B&); };
         }
         namespace Y { }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    o += &probe(
        "P14f op== D moved into Y holding same-key fn",
        "namespace A {
           struct B { friend bool operator==(const B&, const B&); };
           struct D : ::A::B { friend /*f1*/ bool operator==(const ::A::B&, const ::A::B&); };
         }
         namespace Y { bool operator==(const ::A::B&, const ::A::B&); }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    o += &probe(
        "P21a elab-declaring vs partial-member",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }
         namespace B { typedef int* Arg; void f(F<int*>::Tag2*); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P21b elab-declaring direct base (control)",
        "struct G { struct Tag2 {}; };
         namespace A { struct D : G { friend /*f1*/ void f(struct Tag3*); }; }
         namespace B { }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P21c template-arg name via partial",
        "typedef char Tag; typedef double Arg;
         template<class T> struct W {};
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { using Tag = int; };
         namespace A { struct It : F<Arg> { friend /*f1*/ void f(W<Tag>); }; }
         namespace B { typedef int* Arg; void f(W<char>); void f(W<int>); }",
        &[Mv::Decl("A", "It", "B")],
        None,
    );
    o += &probe(
        "P21d elab-existing vs partial-member",
        "typedef double Arg; struct Tag2 {};
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }
         namespace B { typedef int* Arg; void f(F<int*>::Tag2*); void f(::Tag2*); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P21e return type via partial (QF as_if)",
        "typedef char Tag; typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { using Tag = int; };
         namespace q { void f(Tag); void f(int); }
         namespace A { struct It : F<Arg> { friend /*f1*/ void f(Tag); }; }
         namespace B { typedef int* Arg; }",
        &[Mv::Decl("A", "It", "B")],
        Some((true, &["q"])),
    );
    o += &probe(
        "P21f elab-declaring, B has own Tag2",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }
         namespace B { typedef int* Arg; struct Tag2; void f(Tag2*); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P21g elab-declaring kept, nothing moves but Arg",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace Z { typedef int* Arg; }
         namespace A { struct Tag2; void f(Tag2*); }
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        &[Mv::Decl("Z", "Arg", "A")],
        None,
    );
    o += &probe(
        "P21h elab-declaring, D moved, B clean",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }
         namespace B { typedef int* Arg; }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P21i elab-declaring kept, Arg moved, A has f(F<int*>::Tag2*)",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace Z { typedef int* Arg; }
         namespace A { void f(F<int*>::Tag2*); }
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        &[Mv::Decl("Z", "Arg", "A")],
        None,
    );
    o += &probe(
        "P21j elab-declaring kept, Arg moved, no candidate",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace Z { typedef int* Arg; }
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        &[Mv::Decl("Z", "Arg", "A")],
        None,
    );
    o += &probe(
        "P21k elab-declaring kept, Arg moved, typedef candidate",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         typedef F<int*>::Tag2 T2;
         namespace Z { typedef int* Arg; }
         namespace A { void f(T2*); }
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        &[Mv::Decl("Z", "Arg", "A")],
        None,
    );
    o += &probe(
        "P22a no-base elab-declaring, Tag2+f moved in",
        "namespace Z { struct Tag2 {}; void f(Tag2*); }
         namespace A { struct D { friend /*f1*/ void f(struct Tag2*); }; }",
        &[Mv::Decl("Z", "Tag2", "A"), Mv::Decl("Z", "f", "A")],
        None,
    );
    o += &probe(
        "P22b base elab-declaring, typedef T2 moved in? (direct base G has Tag2 after Arg move) minimal",
        "struct G0 { }; struct G1 { struct Tag2 {}; };
         typedef G1::Tag2 T2;
         namespace A { void f(T2*); typedef G0 GB; }
         namespace A { struct D : G1 { friend /*f1*/ void f(struct Tag2*); }; }",
        &[],
        None,
    );
    o += &probe(
        "P21l elab-declaring, D moved to B with typedef candidate",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         typedef F<int*>::Tag2 T2;
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }
         namespace B { typedef int* Arg; void f(T2*); }",
        &[Mv::Decl("A", "D", "B")],
        None,
    );
    o += &probe(
        "P21m elab-declaring, explicit spec, as_if ::B",
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<> struct F<int> { struct Tag2 {}; };
         typedef F<int>::Tag2 T2;
         namespace B { void f(T2*); }
         namespace Z { typedef int Arg; }
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        &[Mv::Decl("Z", "Arg", "A")],
        Some((true, &["B"])),
    );
    // P15 as_if first component held by a base.
    o += &probe(
        "P15a asif-head-in-base",
        "namespace q { void f(int); }
         struct Bq { typedef int q; };
         namespace A { struct D : Bq { friend /*f1*/ void f(int); }; }",
        &[],
        Some((false, &["q"])),
    );
    o += &probe(
        "P15b asif-head-in-partial",
        "namespace q { void f(int); }
         typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct q { static void f(int); }; };
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(int); }; }
         namespace B { typedef int* Arg; }",
        &[Mv::Decl("A", "D", "B")],
        Some((false, &["q"])),
    );
    o += &probe(
        "P15c asif-head-clean-base",
        "namespace q { void f(int); }
         struct Bq { int other; };
         namespace A { struct D : Bq { friend /*f1*/ void f(int); }; }
         namespace B { }",
        &[Mv::Decl("A", "D", "B")],
        Some((false, &["q"])),
    );
    // P16 enum type / nested class template / alias in base.
    o += &probe(
        "P16a enum-in-partial",
        "typedef char Tag; typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { enum Tag { x }; };
         namespace A { struct It : F<Arg> { friend /*f1*/ void f(Tag); }; }
         namespace B { typedef int* Arg; void f(char); void f(F<int*>::Tag); }",
        &[Mv::Decl("A", "It", "B")],
        None,
    );
    o += &probe(
        "P16b scoped-enum-anon-struct",
        "typedef char Tag; typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { union { int Tag; }; };
         namespace A { struct It : F<Arg> { friend /*f1*/ void f(struct Tag*); }; }
         namespace B { typedef int* Arg; void f(char); }",
        &[Mv::Decl("A", "It", "B")],
        None,
    );
    // P17 nested class D inside Outer with bases, Outer moved.
    o += &probe(
        "P17 outer-has-base",
        "typedef char Tag; typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { using Tag = int; };
         namespace A { struct Outer : F<Arg> { struct D { friend /*f1*/ void f(Tag); }; }; }
         namespace B { typedef int* Arg; void f(char); void f(int); }",
        &[Mv::Decl("A", "Outer", "B")],
        None,
    );
    // P18 partial spec moved between namespaces.
    o += &probe(
        "P18 partial-moved",
        "namespace a { template<class T> struct F { }; }
         namespace b { template<class T> struct F { }; }
         typedef char Tag;
         namespace a { template<class T> struct F<T*> { typedef int Tag; }; }
         namespace c { void f(char); void f(int); }
         namespace b { }
         namespace c { struct D : b::F<int*> { friend /*f1*/ void f(Tag); }; }",
        &[Mv::Kind(K::CXXRecord, "F", 2, "a", "b")],
        None,
    );
    // P19 base template moved (primary) -- base name rebinding.
    o += &probe(
        "P19 base-tmpl-moved",
        "typedef char Tag;
         template<class T> struct F { };
         namespace Y { template<class T> struct F { typedef int Tag; }; void f(char); void f(int); }
         namespace A { struct D : F<int> { friend /*f1*/ void f(Tag); }; }",
        &[Mv::Decl("A", "D", "Y")],
        None,
    );
    // P20 kept D, base's namespace gains Tag (should not matter).
    o += &probe(
        "P20 base-ns-gains",
        "namespace M { struct B {}; }
         typedef char Tag;
         namespace Z { typedef int Tag; }
         namespace A { struct D : M::B { friend /*f1*/ void f(Tag); }; void f(char); void f(int); }",
        &[Mv::Decl("Z", "Tag", "M")],
        None,
    );
    o += &probe(
        "P20b D ns gains Tag",
        "namespace M { struct B {}; }
         typedef char Tag;
         namespace Z { typedef int Tag; }
         namespace A { void f(char); void f(int); }
         namespace A { struct D : M::B { friend /*f1*/ void f(Tag); }; }",
        &[Mv::Decl("Z", "Tag", "A")],
        None,
    );
    std::fs::write("/Volumes/AgentWork/kiln-helper/.build/rev1095-probe/out1.txt", &o).unwrap();
    println!("{o}");
}

fn chain_src(levels: usize) -> String {
    let mut s = String::from("typedef char Tag;\nstruct B0 { int u; };\n");
    for i in 1..levels {
        let _ = writeln!(s, "struct B{i} : B{} {{ }};", i - 1);
    }
    let _ = writeln!(
        s,
        "namespace A {{ struct D : B{} {{ friend /*f1*/ void f(Tag); }}; }}\nnamespace Y {{ void f(char); }}",
        levels - 1
    );
    s
}

fn wide_src(n: usize) -> String {
    let mut s = String::from("typedef char Tag;\n");
    for i in 0..n {
        let _ = writeln!(s, "struct B{i} {{ int u{i}; }};");
    }
    let bases: Vec<String> = (0..n).map(|i| format!("B{i}")).collect();
    let _ = writeln!(
        s,
        "namespace A {{ struct D : {} {{ friend /*f1*/ void f(Tag); }}; }}\nnamespace Y {{ void f(char); }}",
        bases.join(", ")
    );
    s
}

fn wide_tmpl_src(n: usize) -> String {
    // one base template with n explicit specializations => 1 + n nodes
    let mut s = String::from("typedef char Tag;\ntemplate<int N> struct F { int u; };\n");
    for i in 0..n {
        let _ = writeln!(s, "template<> struct F<{i}> {{ int u{i}; }};");
    }
    let _ = writeln!(
        s,
        "namespace A {{ struct D : F<1000> {{ friend /*f1*/ void f(Tag); }}; }}\nnamespace Y {{ void f(char); }}"
    );
    s
}

#[test]
fn rev1095_limits() {
    let mut o = String::new();
    for lv in [63usize, 64, 65, 66] {
        o += &probe(&format!("chain levels={lv}"), &chain_src(lv), &[Mv::Decl("A", "D", "Y")], None);
    }
    for n in [255usize, 256, 257] {
        o += &probe(&format!("wide n={n}"), &wide_src(n), &[Mv::Decl("A", "D", "Y")], None);
    }
    for n in [254usize, 255, 256] {
        o += &probe(&format!("wide-tmpl specs={n}"), &wide_tmpl_src(n), &[Mv::Decl("A", "D", "Y")], None);
    }
    let o2: String = o.lines().filter(|l| !l.starts_with("    harness ok")).map(|l| format!("{l}\n")).collect();
    std::fs::write("/Volumes/AgentWork/kiln-helper/.build/rev1095-probe/out_limits.txt", &o2).unwrap();
    println!("{o2}");
}

#[test]
#[ignore = "fresh seeds"]
fn rev1095_fresh_seeds() {
    for seed in [0x1095_A001u64, 0x0DD5_1095] {
        let (cases, rejected, stats, arms, refusals) =
            run_generated_friend_differential(seed, 2_000, 3);
        println!(
            "fresh seed=0x{seed:08X}: {cases} units ({rejected} rejected); stats: {stats:?}\n  arms: {}\n  refusals: {}",
            show_tally(&arms),
            show_tally(&refusals)
        );
    }
}
