//! WP-3775: every `&&` / `||` on a constraint's normalization spine
//! ([temp.constr.normal]/1) — requires-clauses at top level or inside
//! parenthesized sub-expressions to any nesting depth, concept definitions,
//! nested requirements, and substituted/instantiated constraints — records
//! neither `Ast::dependent_oper_candidates` nor an `operator` written-reference
//! entry. Every `&&` / `||` inside an atomic constraint (or outside any
//! constraint, or a fold-expression with an overloadable operand) keeps its
//! candidate set and operator entry.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kiln_ast::expr::{BinaryOp, ExprKind};
use kiln_ast::written_refs::{REF_DEPENDENT, RefRole};
use kiln_ast::{Ast, ExprId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

fn parse_with_std(src: &str, std: Std) -> (SourceManager, FileId, Ast, u32, String) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("spine.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let (ast, errs, diags) = {
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std,
            written_refs: true,
            written_ref_keys: true,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let errs = engine.error_count();
        let diags = sink
            .take()
            .into_iter()
            .map(|d| {
                let ln = line_of(&sm, file, d.span.lo).unwrap_or(0);
                format!("line {ln}: {}", d.message)
            })
            .collect::<Vec<_>>()
            .join("\n");
        (tu.ast, errs, diags)
    };
    (sm, file, ast, errs, diags)
}

fn line_of(sm: &SourceManager, file: FileId, loc: Loc) -> Option<u32> {
    let (fid, off) = sm.offset_of(sm.spelling_loc(loc))?;
    if fid != file {
        return None;
    }
    let text = sm.text(file);
    let line = text[..off as usize].bytes().filter(|&b| b == b'\n').count() as u32 + 1;
    Some(line)
}

fn marked_lines(src: &str, tag: &str) -> BTreeMap<u32, String> {
    let mut out = BTreeMap::new();
    for (idx, line) in src.lines().enumerate() {
        if let Some(pos) = line.find(tag) {
            let label = line[pos + tag.len()..].trim().to_owned();
            out.insert((idx + 1) as u32, label);
        }
    }
    out
}

/// Collects, per 1-based line number:
/// - `cand_lines`: lines where any `BinaryOperator` or `CXXFoldExpr` with
///   `&&`/`||` has `dependent_oper_candidates(e).is_some()`.
/// - `ref_lines`: lines where any `RefRole::Operator` written-ref entry spells
///   `&&` or `||`.
fn logical_op_records(
    sm: &SourceManager,
    file: FileId,
    ast: &Ast,
) -> (BTreeMap<u32, Vec<ExprId>>, BTreeMap<u32, usize>) {
    let mut cand_lines: BTreeMap<u32, Vec<ExprId>> = BTreeMap::new();
    for raw in 1..=ast.exprs.len() as u32 {
        let e = ExprId::new(raw);
        let n = ast.exprs.get(e);
        let is_logical = match n.kind() {
            ExprKind::BinaryOperator => {
                matches!(ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr)
            }
            ExprKind::CXXFoldExpr => {
                matches!(BinaryOp::from_u8(n.aux()), Some(BinaryOp::LAnd | BinaryOp::LOr))
            }
            _ => false,
        };
        if is_logical
            && ast.dependent_oper_candidates(e).is_some()
            && let Some(line) = line_of(sm, file, n.loc())
        {
            cand_lines.entry(line).or_default().push(e);
        }
    }

    let mut ref_lines: BTreeMap<u32, usize> = BTreeMap::new();
    let text = sm.text(file);
    for (id, r) in ast.written_refs.iter() {
        if r.role != RefRole::Operator {
            continue;
        }
        let Some((f1, o1)) = sm.offset_of(sm.spelling_loc(r.range.lo)) else {
            continue;
        };
        let Some((f2, o2)) = sm.offset_of(sm.spelling_loc(r.range.hi)) else {
            continue;
        };
        if f1 != file || f2 != file || o1 >= o2 {
            continue;
        }
        let spell = &text[o1 as usize..o2 as usize];
        if spell == "&&" || spell == "||" {
            let line = text[..o1 as usize].bytes().filter(|&b| b == b'\n').count() as u32 + 1;
            *ref_lines.entry(line).or_default() += 1;
            // Every dependent logical operator entry must carry an open (ADL)
            // definition found set containing the visible namespace-scope op.
            if r.flags & REF_DEPENDENT != 0 {
                let set = ast.written_refs.found_at_definition(id).unwrap_or_else(|| {
                    panic!("line {line}: DEPENDENT operator '{spell}' missing found_at_definition")
                });
                assert!(set.adl(), "line {line}: DEPENDENT operator '{spell}' missing ADL flag");
                assert!(
                    !set.decls.is_empty(),
                    "line {line}: DEPENDENT operator '{spell}' expected non-empty found set"
                );
            }
        }
    }

    (cand_lines, ref_lines)
}

const SPINE_AND_NON_SPINE_SRC: &str = r"
template<class T> struct Pred {
  static constexpr bool value = true;
  static constexpr bool other = true;
};
template<bool B> struct BoxVal { static constexpr bool v = B; };
constexpr bool take(bool b) { return b; }

struct OpTag {};
bool operator&&(OpTag, OpTag);
bool operator||(OpTag, OpTag);

struct OpBool {
  constexpr friend OpBool operator&&(OpBool, OpBool) { return {}; }
  constexpr friend bool operator||(OpBool, OpBool) { return true; }
};

template<class T> concept A = sizeof(T) > 1;
template<class T> concept B = true;

// ---- SPINE shapes (must record NO dependent_oper_candidates and NO operator written-ref) ----
template<class T> concept C_concept_ids = A<T> && B<T>;                                      // @NO-OP concept-ids
template<class T> concept C_concept_dep = Pred<T>::value && B<T>;                            // @NO-OP concept-top-and
template<class T> concept C_concept_or = Pred<T>::value || Pred<T>::other;                   // @NO-OP concept-top-or
template<class T> concept C_concept_paren = (Pred<T>::value && B<T>) || Pred<T>::other;      // @NO-OP concept-paren
template<class T> concept C_concept_deep = (((Pred<T>::value)) && ((B<T> || Pred<T>::other))); // @NO-OP concept-deep-paren

template<class T> requires Pred<T>::value && B<T> void f_top_and();                          // @NO-OP req-top-and
template<class T> requires Pred<T>::value || Pred<T>::other void f_top_or();                 // @NO-OP req-top-or
template<class T> requires (A<T> && B<T>) || C_concept_ids<T> void f_brief_f();              // @NO-OP req-brief-f
template<class T> requires ((A<T>)) && (B<T> || C_concept_ids<T>) void f_brief_g();          // @NO-OP req-brief-g
template<class T> requires (Pred<T>::value && B<T>) || C_concept_dep<T> void f_paren_dep();  // @NO-OP req-paren-dep
template<class T> requires ((Pred<T>::value)) && (Pred<T>::other || B<T>) void f_deep_dep(); // @NO-OP req-deep-dep
template<class T> requires (((Pred<T>::value && Pred<T>::other))) void f_triple_paren();     // @NO-OP req-triple-paren
template<class T> void f_trailing() requires (Pred<T>::value && Pred<T>::other);             // @NO-OP req-trailing-paren

template<class T> void f_lambda() {
  auto l1 = []<class U>() requires (Pred<T>::value && Pred<U>::value) { return 1; };         // @NO-OP lambda-trailing-generic-paren
  auto l2 = [](auto x) requires (Pred<T>::value || Pred<decltype(x)>::value) { return 2; };  // @NO-OP lambda-trailing-paren
  auto l3 = []<class U> requires (Pred<U>::value && B<U>) (U u) { return u; };               // @NO-OP lambda-head-paren-params
  auto l4 = []<class U> requires (Pred<U>::value && B<U>) -> int { return 0; };              // @NO-OP lambda-head-paren-arrow
  (void)l1.template operator()<long>();
  (void)l2(1);
  (void)l3(1);
  (void)l4.template operator()<long>();
}
auto ns_lambda_head_params = []<class U> requires (Pred<U>::value && B<U>) (U u) { return u; }; // @NO-OP ns-lambda-head-params
auto ns_lambda_head_arrow = []<class U> requires (Pred<U>::value && B<U>) -> int { return 0; }; // @NO-OP ns-lambda-head-arrow

template<class T> struct MemberOuter {
  template<class U> requires (Pred<T>::value && Pred<U>::value) void m() {}                  // @NO-OP member-tmpl-paren
  MemberOuter() requires (Pred<T>::value && B<T>) = default;                                 // @NO-OP special-member-paren
  void del() requires (Pred<T>::value || B<T>) = delete;                                     // @NO-OP deleted-member-paren
};

template<class T> concept C_nested_req = requires {
  requires Pred<T>::value && B<T>;                                                           // @NO-OP nested-req-top
  requires (Pred<T>::value || Pred<T>::other);                                               // @NO-OP nested-req-paren
  requires ((Pred<T>::value && B<T>) || Pred<T>::other);                                     // @NO-OP nested-req-deep
};

// Substituted / partially instantiated constraints:
template<class T> struct FriendOuter {
  template<class U> requires (Pred<T>::value && Pred<U>::value)                              // @NO-OP subst-friend-head
  friend struct FriendTarget;
};

template<class T> struct CtadBox {
  template<class U>
    requires (Pred<T>::value && Pred<U>::value)                                              // @NO-OP subst-ctad-head
  CtadBox(T, U)
    requires (Pred<T>::other || Pred<U>::other) {}                                           // @NO-OP subst-ctad-trailing
};

template<class T> struct NestedReqOuter {
  template<class U> static constexpr bool check() {
    return requires {
      requires (Pred<T>::value && Pred<U>::value);                                           // @NO-OP subst-nested-req
    };
  }
};

// Fold over bool-typed concept-ids: operand cannot overload, so already no set/entry.
template<class... Ts> concept FoldConceptIds = (A<Ts> && ...);                               // @NO-OP fold-concept-ids

// ---- NON-SPINE shapes (MUST KEEP dependent_oper_candidates and operator written-ref) ----
template<class T> requires (!(Pred<T>::value && Pred<T>::other)) void ns_not();              // @KEEP-OP under-not
template<class T> concept NS_not_concept = !(Pred<T>::value && Pred<T>::other);              // @KEEP-OP concept-under-not
template<class T> requires (take(Pred<T>::value && Pred<T>::other)) void ns_call_arg();      // @KEEP-OP call-arg
template<class T> requires (bool(Pred<T>::value && Pred<T>::other)) void ns_func_cast();     // @KEEP-OP func-cast
template<class T> requires ((bool)(Pred<T>::value && Pred<T>::other)) void ns_c_cast();      // @KEEP-OP c-cast
template<class T> requires (static_cast<bool>(Pred<T>::value && Pred<T>::other)) void ns_scast(); // @KEEP-OP static-cast
template<class T> concept NS_simple_req = requires(T a, T b) {
  a && b;                                                                                    // @KEEP-OP simple-req
  { a || b };                                                                                // @KEEP-OP compound-req
};
template<class T> requires BoxVal<(Pred<T>::value && Pred<T>::other)>::v void ns_targ();     // @KEEP-OP template-arg
template<class T> requires ((Pred<T>::value && Pred<T>::other) == true) void ns_eq_req();    // @KEEP-OP eq-lhs-req
template<class T> concept NS_eq_concept = (Pred<T>::value && Pred<T>::other) == true;        // @KEEP-OP eq-lhs-concept
template<class T> requires (Pred<T>::value && Pred<T>::other ? true : false) void ns_cond(); // @KEEP-OP cond-req
template<class T> requires ((Pred<T>::value && Pred<T>::other) ? true : false) void ns_cond2(); // @KEEP-OP cond-paren-req
template<class T> concept NS_cond_concept = (Pred<T>::value && Pred<T>::other ? true : false); // @KEEP-OP cond-concept
template<class T> requires (Pred<T>::value && Pred<T>::other, true) void ns_comma();         // @KEEP-OP comma-req
template<class T> requires ((Pred<T>::value && Pred<T>::other), true) void ns_comma2();      // @KEEP-OP comma-paren-req
template<class T> bool ns_ordinary(T a, T b) {
  return (a && b) || a;                                                                      // @KEEP-OP ordinary-expr
}

// Fold expression over type-dependent operand: NOT spine (consistent with sat.rs + normal.rs).
template<class... Ts> requires (Pred<Ts>::value && ...) void fold_dep_req(Ts...);            // @KEEP-OP fold-dep-req
template<class... Ts> concept FoldDepConcept = (Pred<Ts>::value && ...);                     // @KEEP-OP fold-dep-concept

// Mixed spine and non-spine on separate lines of one concept definition:
template<class T> concept C_mixed =
  (Pred<T>::value && B<T>) &&                                                                // @NO-OP mixed-spine-part
  ((Pred<T>::value && Pred<T>::other) == true);                                              // @KEEP-OP mixed-atomic-part

// Exercise instantiations and substitutions of spine & non-spine constraints:
static_assert(C_concept_ids<int>);
static_assert(C_concept_dep<int>);
static_assert(C_concept_or<int>);
static_assert(C_concept_paren<int>);
static_assert(C_concept_deep<int>);
static_assert(C_nested_req<int>);
static_assert(C_mixed<int>);
static_assert(NestedReqOuter<int>::check<long>());
static_assert(FoldConceptIds<int, long>);
static_assert(FoldDepConcept<int, long>);
static_assert(NS_eq_concept<int>);
static_assert(NS_cond_concept<int>);
static_assert(NS_simple_req<OpBool>);

int instantiate_all() {
  FriendOuter<int> fo;
  (void)fo;
  MemberOuter<int> mo;
  mo.m<long>();
  CtadBox cb(1, 2L);
  (void)cb;
  f_lambda<int>();
  fold_dep_req(1, 2);
  bool r = ns_ordinary(OpBool{}, OpBool{});
  return r ? 1 : 0;
}
";

#[test]
fn spine_operators_record_nothing_and_non_spine_keep_lookups() {
    for std in [Std::Cxx23, Std::Cxx26] {
        let (sm, file, ast, errs, diags) = parse_with_std(SPINE_AND_NON_SPINE_SRC, std);
        assert_eq!(errs, 0, "unexpected parse errors in {std:?}:\n{diags}");

        let no_op = marked_lines(SPINE_AND_NON_SPINE_SRC, "// @NO-OP");
        let keep_op = marked_lines(SPINE_AND_NON_SPINE_SRC, "// @KEEP-OP");
        assert!(!no_op.is_empty() && !keep_op.is_empty());

        let (cand_lines, ref_lines) = logical_op_records(&sm, file, &ast);

        let mut failures = Vec::new();
        for (&line, label) in &no_op {
            if let Some(exprs) = cand_lines.get(&line) {
                failures.push(format!(
                    "[{std:?}] line {line} ({label}): spine operator recorded {} dependent_oper_candidates node(s)",
                    exprs.len()
                ));
            }
            if let Some(&n) = ref_lines.get(&line) {
                failures.push(format!(
                    "[{std:?}] line {line} ({label}): spine operator recorded {n} operator written-ref entry(ies)"
                ));
            }
        }

        for (&line, label) in &keep_op {
            if !cand_lines.contains_key(&line) {
                failures.push(format!(
                    "[{std:?}] line {line} ({label}): non-spine operator missing dependent_oper_candidates"
                ));
            }
            if !ref_lines.contains_key(&line) {
                failures.push(format!(
                    "[{std:?}] line {line} ({label}): non-spine operator missing operator written-ref entry"
                ));
            }
        }

        // Also make sure no stray logical operator candidate sets appeared on
        // unmarked lines (e.g. from substituted/instantiated spine nodes).
        let expected_cand: BTreeSet<u32> = keep_op.keys().copied().collect();
        for (&line, exprs) in &cand_lines {
            if !expected_cand.contains(&line) {
                failures.push(format!(
                    "[{std:?}] line {line}: unexpected dependent_oper_candidates on {} logical op node(s)",
                    exprs.len()
                ));
            }
        }

        assert!(failures.is_empty(), "failures:\n{}", failures.join("\n"));
    }
}

/// Overloaded `operator&&` / `operator||` MUST still fire inside atomic
/// constraints (non-spine), and MUST NOT fire on the constraint spine
/// (non-dependent or instantiated).
#[test]
fn overloaded_logical_op_in_atomic_vs_spine() {
    let atomic_ok = r"
struct S {
  constexpr friend bool operator&&(S, S) { return true; }
  constexpr friend bool operator||(S, S) { return true; }
};
constexpr bool id(bool b) { return b; }
template<bool B> struct BBox { static constexpr bool v = B; };

template<class T> concept NotAtom = !(T{} && T{});
template<class T> concept CallAtom = id(T{} && T{});
template<class T> concept CastAtom = bool(T{} && T{});
template<class T> concept CCastAtom = (bool)(T{} && T{});
template<class T> concept ReqAtom = requires { T{} && T{}; };
template<class T> concept TargAtom = BBox<(T{} && T{})>::v;
template<class T> concept EqAtom = (T{} && T{}) == true;
template<class T> concept CondAtom = (T{} && T{} ? true : false);

static_assert(!NotAtom<S>);
static_assert(CallAtom<S>);
static_assert(CastAtom<S>);
static_assert(CCastAtom<S>);
static_assert(ReqAtom<S>);
static_assert(TargAtom<S>);
static_assert(EqAtom<S>);
static_assert(CondAtom<S>);
";
    let (_, _, _, errs, diags) = parse_with_std(atomic_ok, Std::Cxx26);
    assert_eq!(errs, 0, "overloaded operator&& must work inside atomic constraints:\n{diags}");

    // Non-dependent spine with overloaded operator&& (without operator bool):
    // must NOT resolve to operator&&, and must emit exactly 1 non-bool atomic
    // constraint error per constraint (matching clang 19).
    for (label, src) in [
        (
            "concept without operator bool",
            "struct S { constexpr friend bool operator&&(S, S) { return true; } };
             template<class T> concept BadConcept = S{} && S{};",
        ),
        (
            "requires without operator bool",
            "struct S { constexpr friend bool operator&&(S, S) { return true; } };
             template<class T> requires (S{} && S{}) void bad_req();",
        ),
        (
            "concept with operator bool",
            "struct S {
               constexpr operator bool() const { return true; }
               constexpr friend bool operator&&(S, S) { return false; }
             };
             template<class T> concept BadConcept = S{} && S{};",
        ),
        (
            "requires with operator bool",
            "struct S {
               constexpr operator bool() const { return true; }
               constexpr friend bool operator&&(S, S) { return false; }
             };
             template<class T> requires (S{} && S{}) void bad_req();",
        ),
    ] {
        let (_, _, ast, errs, diags) = parse_with_std(src, Std::Cxx26);
        assert_eq!(
            errs, 1,
            "{label}: expected exactly 1 error matching clang 19, got {errs}:\n{diags}"
        );
        assert!(
            diags.contains("atomic constraint must be of type 'bool' (found 'S')"),
            "{label}: expected non-bool atomic constraint diagnostic, got:\n{diags}"
        );
        let oper_entries =
            ast.written_refs.iter().filter(|(_, r)| r.role == RefRole::Operator).count();
        assert_eq!(
            oper_entries, 0,
            "{label}: spine must not record operator&& written-ref entries"
        );
    }
}

/// Substituted spine where an atom becomes a class type with `operator bool`:
/// calling a constrained friend template, evaluating a nested requirement, or
/// deducing a constrained CTAD guide must diagnose a non-`bool` atomic
/// constraint rather than silently converting via `operator bool`.
#[test]
fn substituted_spine_rejects_non_bool_class_atom() {
    for (label, src) in [
        (
            "substituted friend spine",
            r"
struct S {
  constexpr operator bool() const { return true; }
  constexpr friend bool operator&&(S, S) { return false; }
};
template<class T> struct FriendBox {
  template<class U> requires (T{} && true) friend void f(FriendBox, U) {}
};
void g() { FriendBox<S> fb; f(fb, 1); }
",
        ),
        (
            "substituted nested requirement spine",
            r"
struct S {
  constexpr operator bool() const { return true; }
  constexpr friend bool operator&&(S, S) { return false; }
};
template<class T> constexpr bool check() { return requires { requires (T{} && true); }; }
bool b = check<S>();
",
        ),
        (
            "substituted CTAD guide spine",
            r"
struct S {
  constexpr operator bool() const { return true; }
  constexpr friend bool operator&&(S, S) { return false; }
};
template<class T> struct CtadBad {
  template<class U> requires (T{} && true) CtadBad(T, U) {}
};
CtadBad cb(S{}, 1);
",
        ),
    ] {
        let (_, _, ast, errs, diags) = parse_with_std(src, Std::Cxx26);
        assert!(
            errs >= 1 && diags.contains("atomic constraint must be of type 'bool' (found 'S')"),
            "{label}: must reject non-bool class atom, got {errs} errs:\n{diags}"
        );
        let oper_entries =
            ast.written_refs.iter().filter(|(_, r)| r.role == RefRole::Operator).count();
        assert_eq!(
            oper_entries, 0,
            "{label}: spine must not record operator&& written-ref entries"
        );
    }
}
