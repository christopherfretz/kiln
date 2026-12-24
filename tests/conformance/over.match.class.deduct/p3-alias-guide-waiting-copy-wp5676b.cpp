// [over.match.class.deduct]/3 with [expr.prim.req.general]/5: the
// instantiation of `M<Y>` leaves a requires-expression whose first
// requirement names `T` waiting for `T`. In the guide of a member alias
// template its enclosing levels are lost (WP-6138), so the deduced type
// keeps it. kiln says so instead of guessing: neither a wrong type nor
// another overload. Every line here is valid.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang 22 accepts the program, clang 19 has other errors
//@ diag: 56:13 error "kiln: internal error: class template argument deduction through 'M<Y>::Value' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 57:12 error "kiln: internal error: class template argument deduction through 'M<Y>::Type' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 58:13 error "kiln: internal error: class template argument deduction through 'M<Y>::Names' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 59:14 error "kiln: internal error: class template argument deduction through 'M<Y>::Params' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 60:22 error "kiln: internal error: class template argument deduction through 'M<Y>::ThroughDefault' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 61:17 error "kiln: internal error: class template argument deduction through 'M<Y>::N<Y>::Two' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 62:9 error "kiln: internal error: class template argument deduction through 'Outside' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 63:25 error "kiln: internal error: class template argument deduction through 'M<Y>::Type' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 43:47 error "kiln: internal error: class template argument deduction through 'M<Y>::Value' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 45:53 error "kiln: internal error: class template argument deduction through 'M<Y>::Value' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 52:53 error "kiln: internal error: class template argument deduction through 'Unseen<Y>::A' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 53:49 error "kiln: internal error: class template argument deduction through 'Unseen<Y>::A' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 54:54 error "kiln: internal error: class template argument deduction through 'Unseen<Y>::A' meets a requires-expression that waits for template arguments (not implemented)"
struct Y { char c[1]; using y = int; int size() const; };
struct Z { char c[2]; using z = int; int len() const; };
template <bool B> struct Yes { static constexpr bool v = B; };
template <class T, bool B> struct Box { Box(T) {} static constexpr bool v = B; };
template <class T, class F> struct TypeBox { TypeBox(T) {} T t; };
template <class O> struct M {
  template <class T> using Value = Box<T, requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
  template <class T> using Type = TypeBox<T, Yes<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>>;
  template <class T> using Names = Box<T, requires { typename T::z; typename O::y; }>;
  template <class T> using Params = Box<T, requires(T t, O o) { t.len(); o.size(); }>;
  template <class T, bool B = requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>
  struct Default { Default(T) {} };
  template <class T> using ThroughDefault = Default<T>;
  template <class U> struct N {
    template <class T> using Two = Box<T, requires { requires sizeof(T) == 2; requires sizeof(O) == sizeof(U); }>;
  };
};
// An alias template outside the class.
template <class T> using Outside = M<Y>::Default<T>;
// The guide is not another overload's chance.
template <class T> auto pick(int) -> decltype(M<Y>::Value(T{}), 1) { return 1; }
template <class T> int pick(long) { return 2; }
template <class T> bool in_template() { M<Y>::Value a(T{}); return a.v; }
// Nothing looks at the type: valid, and an error here all the same.
struct Trace { Trace(); ~Trace(); };
template <class T, class F> struct Traced : Trace { Traced(T) {} operator int() const { return F::v; } };
template <class O> struct Unseen {
  template <class T> using A = Traced<T, Yes<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>>;
};
template <class T> int argument(T t) { Unseen<Y>::A a(t); return sizeof(t); }
template <class T> int written() { Unseen<Y>::A a(Z{}); return 4; }
template <class T> int converted(T t) { Unseen<Y>::A a(t); return a; }

M<Y>::Value value(Z{});
M<Y>::Type type(Z{});
M<Y>::Names names(Z{});
M<Y>::Params params(Z{});
M<Y>::ThroughDefault through(Z{});
M<Y>::N<Y>::Two two(Z{});
Outside outside(Z{});
using Unused = decltype(M<Y>::Type(Z{}), 1);
int p = pick<Z>(0);
bool t = in_template<Z>();
int u = argument(Z{}) + written<int>() + converted(Z{});
