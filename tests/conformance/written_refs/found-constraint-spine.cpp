// Constraint normalization spine operators (spec/ast.md §18.12.4.1, WP-3775):
// - Every `&&` and `||` on a constraint's normalization spine
//   ([temp.constr.normal]/1: top-level and parenthesized sub-expressions of a
//   requires-clause to any depth, concept definitions, nested requirements,
//   and substituted/instantiated constraints) records neither
//   `dependent_oper_candidates` nor an `operator` written-reference entry.
// - Every `&&` and `||` inside an atomic constraint (under `!`, inside a call
//   argument, a cast, a requires-expression simple/compound requirement, a
//   template argument, a comparison/ternary/comma operand, or a fold-expression
//   with an overloadable operand) or outside a constraint keeps its candidate
//   set and `operator` entry.
//@ written-refs: found-constraint-spine.refs
template <class T> struct Pred {
  static constexpr bool value = true;
  static constexpr bool other = true;
};
template <bool V> struct BoxVal {
  static constexpr bool v = V;
};
constexpr bool take(bool b) { return b; }

struct OpTag {};
bool operator&&(OpTag, OpTag);
bool operator||(OpTag, OpTag);

template <class T> concept A = sizeof(T) > 1;
template <class T> concept B = true;
template <class T> concept C = A<T> && B<T>;
template <class T> concept D = Pred<T>::value && B<T>;
template <class T> concept E = (Pred<T>::value && B<T>) || Pred<T>::other;
template <class T> concept Deep = (((Pred<T>::value)) && ((B<T> || Pred<T>::other)));

template <class T> requires (A<T> && B<T>) || C<T> void f() {}
template <class T> requires ((A<T>)) && (B<T> || C<T>) void g() {}
template <class T> requires (Pred<T>::value && B<T>) || D<T> void f_dep() {}
template <class T> requires ((Pred<T>::value)) && (B<T> || Pred<T>::other) void g_dep() {}
template <class T> void trailing_dep() requires (Pred<T>::value && Pred<T>::other) {}

template <class T> concept NestedReq = requires {
  requires Pred<T>::value && B<T>;
  requires (Pred<T>::value || Pred<T>::other);
};

template <class T> struct FriendOuter {
  template <class U> requires (Pred<T>::value && Pred<U>::value)
  friend struct FriendHelper;
};

template <class T> struct CtadBox {
  template <class U>
    requires (Pred<T>::value && Pred<U>::value)
  CtadBox(T, U)
    requires (Pred<T>::other || Pred<U>::other) {}
};

template <class... Ts> concept FoldIds = (A<Ts> && ...);
template <class... Ts> concept FoldDep = (Pred<Ts>::value && ...);

// Non-spine atomic constraints (keep operator entries with def=1+adl):
template <class T> requires (!(Pred<T>::value && Pred<T>::other)) void ns_not() {}
template <class T> requires (take(Pred<T>::value && Pred<T>::other)) void ns_call() {}
template <class T> requires (bool(Pred<T>::value && Pred<T>::other)) void ns_cast() {}
template <class T> requires ((bool)(Pred<T>::value && Pred<T>::other)) void ns_ccast() {}
template <class T> concept NS_req_body = requires(T a, T b) {
  a && b;
  { a || b };
};
template <class T> requires BoxVal<(Pred<T>::value && Pred<T>::other)>::v void ns_targ() {}
template <class T> requires ((Pred<T>::value && Pred<T>::other) == true) void ns_eq() {}
template <class T> requires (Pred<T>::value && Pred<T>::other ? true : false) void ns_cond() {}
template <class T> bool ns_ordinary(T a, T b) { return (a && b) || a; }

int run() {
  f<int>();
  g<int>();
  f_dep<int>();
  g_dep<int>();
  trailing_dep<int>();
  ns_call<int>();
  ns_cast<int>();
  ns_ccast<int>();
  ns_targ<int>();
  ns_eq<int>();
  ns_cond<int>();
  FriendOuter<int> fo;
  (void)fo;
  CtadBox cb(1, 2L);
  (void)cb;
  bool ok = NestedReq<int> && Deep<int> && FoldIds<int, long> && FoldDep<int, long> &&
            NS_req_body<bool> && ns_ordinary(true, true);
  return ok ? 0 : 1;
}
