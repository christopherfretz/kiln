// [dcl.attr.deprecated]/4, [temp.alias] (WP-4835): at clang compat 22, a
// `[[deprecated]]` member typedef (of a class or class template) reached
// through `typename T::X` in an alias template substitution warns once per
// non-deprecated use at the alias's `using` keyword (without an alias
// instantiation note when delayed at namespace/class scope, and with one inside
// a function body or member alias of a non-deprecated class), suppressed inside
// deprecated contexts and concept requirements.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 63:19 warning "'Y' is deprecated: bx"
//@ diag: 62:42 note "'Y' has been explicitly marked deprecated here"
//@ diag: 63:19 warning "'Y' is deprecated: bx"
//@ diag: 62:42 note "'Y' has been explicitly marked deprecated here"
//@ diag: 63:19 warning "'Y' is deprecated: bx"
//@ diag: 62:42 note "'Y' has been explicitly marked deprecated here"
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 80:3 note "in instantiation of template type alias 'A' requested here"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:19 warning "'X' is deprecated: x"
//@ diag: 81:24 note "in instantiation of template type alias 'A' requested here"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:20 warning "'lv2' is deprecated: lv"
//@ diag: 81:5 note "'lv2' has been explicitly marked deprecated here"
//@ diag: 85:42 warning "'X' is deprecated: x"
//@ diag: 86:16 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 85:42 warning "'X' is deprecated: x"
//@ diag: 87:38 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 91:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 91:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 91:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 91:19 warning "'X' is deprecated: x"
//@ diag: 52:22 note "'X' has been explicitly marked deprecated here"
struct S { using X [[deprecated("x")]] = int; };
template<class T> struct Wrap { using type = T; };
template<class T> using A = typename Wrap<typename T::X>::type;
using SS = S;
A<SS> v1;
struct U { A<SS> m; };
A<SS> v2;
A<S> v3;

// Class template with deprecated typedef member:
template<class U> struct Box { using Y [[deprecated("bx")]] = U; };
template<class T> using B = typename Wrap<typename T::Y>::type;
B<Box<int>> b1;
struct U2 { B<Box<int>> m; };
B<Box<int>> b2;

// Suppressed inside deprecated contexts:
[[deprecated("g")]] void g() { A<SS> d1; (void)d1; }
struct [[deprecated("ds")]] DS { A<SS> m1; };
[[deprecated("dv")]] A<SS> dv;
struct Holder { [[deprecated("dm")]] A<SS> dm; };

// Nested alias templates:
template<class T> using Outer = A<T>;
Outer<SS> o1;
Outer<SS> o2;

void in_fn() {
  A<SS> lv1;
  [[deprecated("lv")]] A<SS> lv2;
  (void)lv1; (void)lv2;
}

struct NonDeprHolder { template<class T> using MA = typename T::X; };
NonDeprHolder::MA<S> ma1;
[[deprecated("ma2")]] NonDeprHolder::MA<S> ma2;

// Repeated occurrence inside one alias template:
template<class P, class Q> struct PairT {};
template<class T> using Pair = PairT<typename T::X, typename T::X>;
Pair<S> p1;
Pair<S> p2;

// Concept requirements do not warn:
template<class T> concept HasX = requires { typename T::X; };
static_assert(HasX<S>);
