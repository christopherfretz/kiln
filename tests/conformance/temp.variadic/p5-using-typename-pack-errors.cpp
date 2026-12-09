// [namespace.udecl]/1, [temp.variadic]/5: diagnostics for pack-expanded
// `using typename Ts::In...;` in class templates:
// - conflicting distinct types (pack size 2, structs or aliases);
// - empty-pack use (member variable, alias, function parameter, nested NNS,
//   member template default arg, static member, instantiated member fn body);
// - non-type target;
// - missing `...` (unexpanded pack);
// - spurious `...` (no packs);
// - repeated dependent `using typename Ts::In...;`.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 47:22 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 50:21 note "in instantiation of template class 'ConflictBox<B1, B2>' requested here"
//@ diag: 45:20 note "target of using declaration"
//@ diag: 44:20 note "conflicting declaration"
//@ diag: 58:22 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 60:26 note "in instantiation of template class 'AliasConflictBox<A1, A2>' requested here"
//@ diag: 56:19 note "target of using declaration"
//@ diag: 55:19 note "conflicting declaration"
//@ diag: 65:3 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 67:14 note "in instantiation of template class 'EmptyField<>' requested here"
//@ diag: 71:13 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 73:14 note "in instantiation of template class 'EmptyAlias<>' requested here"
//@ diag: 77:10 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 79:14 note "in instantiation of template class 'EmptyParam<>' requested here"
//@ diag: 83:12 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 85:15 note "in instantiation of template class 'EmptyNested<>' requested here"
//@ diag: 89:30 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 91:19 note "in instantiation of template class 'EmptyDefaultArg<>' requested here"
//@ diag: 95:28 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 97:44 note "in instantiation of static data member 'EmptyStatic<>::w' requested here"
//@ diag: 108:22 error "'typename' keyword used on a non-type"
//@ diag: 111:24 note "in instantiation of template class 'NonTypeBox<BadNonType>' requested here"
//@ diag: 106:42 note "target of using declaration"
//@ diag: 115:18 error "using declaration contains unexpanded parameter pack 'Ts'"
//@ diag: 120:23 error "pack expansion does not contain any unexpanded parameter packs"
//@ diag: 126:22 error "redeclaration of using declaration"
//@ diag: 125:22 note "previous using declaration"
//@ diag: 101:20 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 103:48 note "in instantiation of member function 'EmptyMethod<>::f' requested here"

// 1. Conflicting distinct types (pack size 2).
struct B1 { struct In { static constexpr int k = 1; }; };
struct B2 { struct In { static constexpr int k = 2; }; };
template <class... Ts> struct ConflictBox : Ts... {
  using typename Ts::In...;
  static constexpr int w = In::k;
};
ConflictBox<B1, B2> conflict_box;

// 2. Conflicting distinct aliases (pack size 2).
struct TA { static constexpr int k = 1; };
struct TB { static constexpr int k = 2; };
struct A1 { using In = TA; };
struct A2 { using In = TB; };
template <class... Ts> struct AliasConflictBox : Ts... {
  using typename Ts::In...;
};
AliasConflictBox<A1, A2> alias_conflict_box;

// 3. Empty pack use in member variable, alias, param, nested NNS, default arg.
template <class... Ts> struct EmptyField : Ts... {
  using typename Ts::In...;
  In x;
};
EmptyField<> empty_field;

template <class... Ts> struct EmptyAlias : Ts... {
  using typename Ts::In...;
  using A = In;
};
EmptyAlias<> empty_alias;

template <class... Ts> struct EmptyParam : Ts... {
  using typename Ts::In...;
  void f(In);
};
EmptyParam<> empty_param;

template <class... Ts> struct EmptyNested : Ts... {
  using typename Ts::In...;
  typename In::Deep d;
};
EmptyNested<> empty_nested;

template <class... Ts> struct EmptyDefaultArg : Ts... {
  using typename Ts::In...;
  template <class U, int N = In::k> struct M { static constexpr int v = N; };
};
EmptyDefaultArg<> empty_default_arg;

template <class... Ts> struct EmptyStatic : Ts... {
  using typename Ts::In...;
  static constexpr int w = In::k;
};
int empty_static() { return EmptyStatic<>::w; }

template <class... Ts> struct EmptyMethod : Ts... {
  using typename Ts::In...;
  int f() { return In::k; }
};
int empty_method() { EmptyMethod<> e; return e.f(); }

// 4. Non-type target.
struct BadNonType { static constexpr int In = 1; };
template <class... Ts> struct NonTypeBox : Ts... {
  using typename Ts::In...;
  In x;
};
NonTypeBox<BadNonType> bad_nontype;

// 5. Unexpanded pack (missing `...`).
template <class... Ts> struct MissingEllipsis : Ts... {
  using typename Ts::In;
};

// 6. Pack expansion without packs (spurious `...`).
template <class T> struct SpuriousEllipsis : T {
  using typename T::In...;
};

// 7. Repeated dependent `using typename Ts::In...;`.
template <class... Ts> struct RepeatedPack : Ts... {
  using typename Ts::In...;
  using typename Ts::In...;
};
