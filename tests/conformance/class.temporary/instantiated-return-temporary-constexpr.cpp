// [class.temporary]/4, [stmt.return]/2, [dcl.fct.default]/5, [temp.inst],
// [expr.const]: as instantiated-return-temporary-constexpr-cxx17.cpp, for
// the C++20 forms: a temporary with a constexpr destructor (which changes
// or frees what the operand reads), consteval call operators and a lambda
// with a template parameter list. The temporary is destroyed after the
// instantiated conversion of the `return` operand or default argument
// reads it.
//@ std: c++20
//@ strict-diags

struct X {
  int v;
  constexpr X(int) : v(1) {}
};
// A temporary whose class has a non-trivial constexpr destructor, which
// overwrites the member read.
struct D {
  int v;
  constexpr D(int) : v(1) {}
  constexpr ~D() { v = 99; }
};
constexpr auto L1 = [](auto) { return D(0).v; };
static_assert(L1(0) == 1);
template <class T> constexpr auto deduced(T) { return D(0).v; }
static_assert(deduced(0) == 1);
// A destructor that frees the object the operand reads.
struct Box {
  int *p;
  constexpr Box() : p(new int(7)) {}
  constexpr ~Box() { delete p; }
};
constexpr auto L2 = [](auto) { return *Box().p; };
static_assert(L2(0) == 7);
template <class T> constexpr T dependent() { return *Box().p; }
static_assert(dependent<long>() == 7);
// Consteval call operators.
constexpr auto L3 = [](auto) consteval { return X(0).v; };
static_assert(L3(0) == 1);
template <class T> struct CT {
  static consteval int g() { return [](auto) consteval { return D(0).v; }(0); }
};
static_assert(CT<int>::g() == 1);
// A template parameter list.
constexpr auto L4 = []<class T>(T) { return D(0).v; };
static_assert(L4(0) == 1);
// A default argument whose temporary has a non-trivial destructor.
template <class T> constexpr T by_value(T t = D(0).v) { return t; }
static_assert(by_value<int>() == 1);
template <class T> constexpr T boxed(T t = *Box().p) { return t; }
static_assert(boxed<int>() == 7);
