// Node-to-set join regression test (spec/ast.md §18.12.4.1, WP-3717):
// 1. A function template overload set found through a using-declaration
//    keeps its using-shadows in the definition found set (matching
//    `Ast::unresolved_found_pairs`).
// 2. An unqualified class-member function template-id call (`sink<T>(t)`,
//    `f<int>(T{})`) suppresses ADL ([basic.lookup.argdep]/1): closed
//    `def=1` without `+adl`, so further pattern nodes rebuilt by
//    instantiation agree on `adl == false`.
// 3. A block-scope function declaration called with a dependent argument
//    suppresses ADL ([basic.lookup.argdep]/1) and stays a resolved
//    `DeclRefExpr` rather than an ADL `UnresolvedLookupExpr`.
// 4. Constraint conjunction (`&&`) and disjunction (`||`) in a
//    requires-clause ([temp.constr.op]/1) are not overloadable operators
//    and record neither `dependent_oper_candidates` nor operator entries.
// 5. Dependent operators whose operands can never instantiate to a class
//    or enumeration type (`T* != T*`, `T* += int`, fold over concept-ids
//    of type `bool`) record neither `dependent_oper_candidates` (§8.5) nor
//    operator entries (§18.13.6).
// 6. Discarded `if constexpr` branches and unevaluated operands
//    (`sizeof`, `decltype`, `noexcept`) satisfy the join like ordinary
//    pattern expressions, while GNU thread-safety attribute arguments
//    parsed for the table alone (§18.8) record no pattern node or set.
//@ written-refs: found-node-join.refs
namespace ns {
template <class T> void swap_ft(T &a, T &b) {
  T tmp = a;
  a = b;
  b = tmp;
}
template <class T, unsigned long N> void swap_ft(T (&a)[N], T (&b)[N]) {
  for (unsigned long i = 0; i != N; ++i)
    swap_ft(a[i], b[i]);
}
struct Tag {
  int v;
};
int local_fn(Tag);
} // namespace ns

template <class T> struct Pair {
  T first, second;
  void swap_with(Pair &other) {
    using ns::swap_ft;
    swap_ft(first, other.first);
  }
};

struct MemberTmpl {
  template <class U, class T> static T f(T x) { return x; }
  template <class T> using ok = decltype(f<int>(T{}));
};
template <class T> struct UseMemberAlias {
  MemberTmpl::ok<T> m;
};

template <class U> struct DepMemberTmpl {
  template <class V, class T> static V g(T);
  template <class T> using ok = decltype(g<U>(T{}));
  template <class T> static int call_g(T t) { return sizeof(g<U>(t)); }
};

void local_fn(int);
template <class T> void block_scope(T t) {
  void local_fn(int);
  local_fn(t);
}

template <class T> struct Pred {
  static constexpr bool value = true;
};
template <class... Ts>
  requires(sizeof...(Ts) > 0) && (Pred<Ts>::value && ...)
int constrained_fn(Ts...) {
  return 1;
}

template <class T> bool ptr_ne(T *a, T *b) { return a != b; }
template <class T> T *ptr_add_eq(T *p, int n) {
  p += n;
  return p;
}
template <class T> concept AlwaysTrue = true;
template <class... Is> concept AllTrue = (AlwaysTrue<Is> && ...);
static_assert(AllTrue<int, long>);

struct Val {
  int x;
};
int helper(int);
int helper(Val);
Val operator+(Val, Val);

template <class T> struct GuardedBox {
  T val;
  int x __attribute__((guarded_by(helper(val))));
  int y __attribute__((guarded_by(val + val)));
  int go(T t) {
    if constexpr (false) {
      helper(t);
      (void)(t + t);
    }
    if constexpr (sizeof(T) > 100) {
      helper(t);
      (void)(t + t);
    }
    unsigned long a = sizeof(helper(t));
    unsigned long b = sizeof(t + t);
    using C = decltype(helper(t));
    using D = decltype(t + t);
    bool n1 = noexcept(helper(t));
    bool n2 = noexcept(t + t);
    (void)(sizeof(C) + sizeof(D));
    return (int)(a + b + n1 + n2);
  }
};

int run() {
  Pair<int> p1{1, 2}, p2{3, 4};
  p1.swap_with(p2);
  UseMemberAlias<int> u{};
  DepMemberTmpl<long>::ok<char> d = 0;
  int cg = DepMemberTmpl<long>::call_g('a');
  block_scope(1);
  int cf = constrained_fn(1, 2);
  int arr[2] = {1, 2};
  bool pne = ptr_ne(arr, ptr_add_eq(arr, 1));
  GuardedBox<Val> gb{};
  return p1.first + u.m + (int)d + cg + cf + pne + gb.go(Val{1});
}
