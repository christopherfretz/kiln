// [class.temporary]/4, [stmt.return]/2, [dcl.fct.default]/5, [temp.inst],
// [expr.const]: a temporary materialized in the operand of a `return` of an
// instantiated function, or in an instantiated default argument, lives
// until the end of the full-expression, which includes the conversion of
// the operand to the return or parameter type. That type was deduced or
// dependent in the template, so the instantiation converts the operand,
// and the conversion reads the temporary before it is destroyed (clang's
// `TransformInitializer` strips the pattern's full-expression). Kiln put
// the conversion outside the pattern's full-expression, so constant
// evaluation read `X(0).v` after `X(0)` was destroyed: "read of object
// outside its lifetime". Valid at C++17; the C++20 forms are in
// instantiated-return-temporary-constexpr.cpp.
//@ std: c++17
//@ strict-diags

struct X {
  int v;
  constexpr X(int) : v(1) {}
  constexpr const X *self() const { return this; }
  constexpr const X *operator->() const { return this; }
};
constexpr int get(const X &x) { return x.v; }

// A member of a temporary through `.` in a generic lambda.
inline constexpr auto L1 = [](auto) { return X(0).v; };
static_assert(L1(0) == 1, "");
// Through `->`: an overloaded `operator->` of the temporary, and a
// pointer a member call of the temporary returns.
constexpr auto L2 = [](auto) { return X(0)->v; };
static_assert(L2(0) == 1, "");
constexpr auto L3 = [](auto) { return X(0).self()->v; };
static_assert(L3(0) == 1, "");
// A generic lambda in a non-generic one, and the reverse.
constexpr int nested() { return [] { return [](auto) { return X(0).v; }(0); }(); }
static_assert(nested() == 1, "");
constexpr auto L4 = [](auto) { return [] { return X(0).v; }(); };
static_assert(L4(0) == 1, "");
// A non-generic lambda in a function template and in a member of a class
// template: its call operator is instantiated with the enclosing one.
template <class T> constexpr int in_function_template() { return [] { return X(0).v; }(); }
static_assert(in_function_template<int>() == 1, "");
template <class T> struct MT {
  static constexpr int g() { return [] { return X(0).v; }(); }
};
static_assert(MT<int>::g() == 1, "");
// A lifetime-extended temporary and a temporary argument (these were
// already accepted).
constexpr auto L5 = [](auto) { const X &r = X(0); return r.v; };
static_assert(L5(0) == 1, "");
constexpr auto L6 = [](auto) { return get(X(0)); };
static_assert(L6(0) == 1, "");
// A function template whose return type is deduced, or dependent.
template <class T> constexpr auto deduced(T) { return X(0).v; }
static_assert(deduced(0) == 1, "");
template <class T> constexpr T dependent() { return X(0).v; }
static_assert(dependent<long>() == 1, "");
// A default argument of a dependent parameter type, of a function
// template and of a member function template, by value and by reference:
// its temporaries live until the end of the call's full-expression.
template <class T> constexpr T by_value(T t = X(0).v) { return t; }
static_assert(by_value<int>() == 1, "");
struct H {
  template <class T> constexpr T f(T t = X(0)->v) const { return t; }
};
static_assert(H().f<int>() == 1, "");
template <class T> constexpr const T &by_ref(const T &r = X(0).v) { return r; }
static_assert(by_ref<int>() == 1, "");
// A non-generic lambda.
constexpr auto L7 = [](int) { return X(0).v; };
static_assert(L7(0) == 1, "");
