// [dcl.attr.deprecated]/4, [temp.alias] (WP-4835): at clang compat 19, a
// `[[deprecated]]` member typedef reached through `typename T::X` in an alias
// template substitution does not warn (alias-member-typedef-clang22.cpp tests
// clang 22), while deprecated calls inside an alias template still warn (with
// the alias instantiation note on member `using` alias-declarations, and
// delayed without the note on fields).
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang<22
//@ diag: 25:38 warning "'depf' is deprecated: df"
//@ diag: 24:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 25:38 warning "'depf' is deprecated: df"
//@ diag: 33:13 note "in instantiation of template type alias 'D' requested here"
//@ diag: 24:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 25:38 warning "'depf' is deprecated: df"
//@ diag: 41:17 note "in instantiation of template type alias 'D' requested here"
//@ diag: 24:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 72:20 warning "'lv2' is deprecated: lv"
//@ diag: 71:5 note "'lv2' has been explicitly marked deprecated here"
struct S { using X [[deprecated("x")]] = int; };
template<class T> struct Wrap { using type = T; };
template<class T> using A = typename Wrap<typename T::X>::type;
[[deprecated("df")]] int depf(int);
template<class T> using D = decltype(depf(T()));
using SS = S;
A<SS> v1;
struct U { A<SS> m; D<int> dm; };
A<SS> v2;
A<S> v3;

struct M {
  using Z = D<int>;
  using ZA = A<S>;
};

struct OuterCls {
  struct Inner {
    A<SS> im;
    using IZ = A<S>;
    using IZD = D<int>;
  };
};

struct SelfAlias {
  template<class T> using MA = typename T::X;
  MA<S> sm;
  using SZ = MA<S>;
};

// Class template with deprecated typedef member:
template<class U> struct Box { using Y [[deprecated("bx")]] = U; };
template<class T> using B = typename Wrap<typename T::Y>::type;
B<Box<int>> b1;
struct U2 { B<Box<int>> m; };
B<Box<int>> b2;

// Suppressed inside deprecated contexts:
[[deprecated("g")]] void g() { A<SS> d1; (void)d1; }
struct [[deprecated("ds")]] DS { A<SS> m1; using Z = A<S>; using ZD = D<int>; };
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
  struct Local {
    A<S> m;
    [[deprecated("lm")]] A<S> lm;
    using Z = A<S>;
  };
  (void)Local{};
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
