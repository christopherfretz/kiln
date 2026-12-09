// [dcl.attr.deprecated]/4, [temp.alias] (WP-4835): at clang compat 22, a
// `[[deprecated]]` member typedef (of a class or class template) reached
// through `typename T::X` in an alias template substitution warns once per
// non-deprecated use at the alias's `using` keyword; namespace/class-scope
// declarators delay warnings from pure file-scope alias frames (omitting the
// alias instantiation note), while member `using` alias-declarations,
// function-body uses, and member alias templates emit immediately with the
// alias instantiation note.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 84:38 warning "'depf' is deprecated: df"
//@ diag: 83:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 84:38 warning "'depf' is deprecated: df"
//@ diag: 92:13 note "in instantiation of template type alias 'D' requested here"
//@ diag: 83:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 93:14 note "in instantiation of template type alias 'A' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 99:16 note "in instantiation of template type alias 'A' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 84:38 warning "'depf' is deprecated: df"
//@ diag: 100:17 note "in instantiation of template type alias 'D' requested here"
//@ diag: 83:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 105:21 warning "'X' is deprecated: x"
//@ diag: 106:3 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 105:21 warning "'X' is deprecated: x"
//@ diag: 107:14 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 112:19 warning "'Y' is deprecated: bx"
//@ diag: 111:42 note "'Y' has been explicitly marked deprecated here"
//@ diag: 112:19 warning "'Y' is deprecated: bx"
//@ diag: 111:42 note "'Y' has been explicitly marked deprecated here"
//@ diag: 112:19 warning "'Y' is deprecated: bx"
//@ diag: 111:42 note "'Y' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 129:3 note "in instantiation of template type alias 'A' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 130:24 note "in instantiation of template type alias 'A' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 131:20 warning "'lv2' is deprecated: lv"
//@ diag: 130:5 note "'lv2' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'X' is deprecated: x"
//@ diag: 135:15 note "in instantiation of template type alias 'A' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 140:42 warning "'X' is deprecated: x"
//@ diag: 141:16 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 140:42 warning "'X' is deprecated: x"
//@ diag: 142:38 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 146:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 146:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 146:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 146:19 warning "'X' is deprecated: x"
//@ diag: 80:22 note "'X' has been explicitly marked deprecated here"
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
