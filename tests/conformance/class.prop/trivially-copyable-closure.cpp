// [class.prop]/1, [special]/6, [expr.prim.lambda.closure]/13: the copy
// assignment operator of a closure type with a capture is deleted, so it is
// no eligible member and does not keep the closure type from being
// trivially copyable, whatever the capture's class assigns with (WP-5832;
// the rule for deleted members is WP-1452's, docs/status/deviations.md).
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang counts a deleted member as eligible
//@ skip(gcc): so does g++ here
struct Assign { int i; Assign &operator=(const Assign &); };
struct Copy { int i; Copy(const Copy &); };
extern Assign a;
extern Copy c;
inline auto with_assign = [a = a] {};
inline auto with_copy = [c = c] {};
struct Deleted { Assign a; Deleted(const Deleted &) = default; Deleted &operator=(const Deleted &) = delete; };
static_assert(!__is_trivially_copyable(Assign));
static_assert(__is_trivially_copyable(Deleted));
static_assert(__is_trivially_copyable(decltype(with_assign)));
static_assert(!__is_trivially_copyable(decltype(with_copy)));
