// [basic.lookup.unqual]/6, [basic.scope.pdecl]/7.2, [dcl.type.elab]/4:
// In a friend declaration whose declarator-id is a qualified-id naming a class
// or namespace S, unqualified lookup after the declarator-id searches S before
// enclosing lexical scopes; when an elaborated-type-specifier finds no visible
// tag in either, it declares (or redeclares a hidden friend tag) in the
// smallest namespace or block scope enclosing the friend declaration itself.
// Matches C++23 and GCC 16 (standard-over-clang). WP-3868.
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang 19/22 do not enter namespace declarator scope for qualified friends per C++23 [basic.lookup.unqual]/6 and inject new elaborated tags into the qualifier's namespace

// 1. Friend function template specialization when `acme1::MB` already exists:
//    [basic.lookup.unqual]/6 lookup in `acme1` finds `acme1::MB`, so the friend
//    is `acme1::fs<acme1::MB>`.
namespace acme1 {
struct MB {};
template <class T> int fs(T *);
} // namespace acme1
namespace legacy1 {
struct A {
  friend struct MB;
  friend int ::acme1::fs<>(struct MB *);

private:
  int secret = 1;
};
struct MB {};
} // namespace legacy1
namespace acme1 {
template <class T> int fs(T *) {
  legacy1::A a;
  return a.secret;
}
} // namespace acme1
int x1 = acme1::fs((acme1::MB *)nullptr);

// 2. Function-template friend when both `acme2::MB` and `legacy2::MB` exist:
//    lookup in `acme2` finds `acme2::MB`.
namespace legacy2 {
struct MB;
}
namespace acme2 {
struct MB {};
template <class T> int g(T, legacy2::MB *);
template <class T> int g(T, acme2::MB *);
} // namespace acme2
namespace legacy2 {
struct A {
  template <class T> friend int ::acme2::g(T, struct MB *);

private:
  int secret = 2;
};
struct MB {};
} // namespace legacy2
namespace acme2 {
template <class T> int g(T, legacy2::MB *) { return 0; }
template <class T> int g(T, acme2::MB *) {
  legacy2::A a;
  return a.secret;
}
} // namespace acme2
int x2 = acme2::g(1, (acme2::MB *)nullptr);

// 3. Plain qualified friend function when both `acme3::MB` and `legacy3::MB`
//    exist: lookup in `acme3` finds `acme3::MB`.
namespace legacy3 {
struct MB;
}
namespace acme3 {
struct MB {};
int h(legacy3::MB *);
int h(acme3::MB *);
} // namespace acme3
namespace legacy3 {
struct A {
  friend int ::acme3::h(struct MB *);

private:
  int secret = 3;
};
struct MB {};
} // namespace legacy3
namespace acme3 {
int h(legacy3::MB *) { return 0; }
int h(acme3::MB *) {
  legacy3::A a;
  return a.secret;
}
} // namespace acme3

// 4. Unqualified parameter type resolved in qualifier namespace.
namespace acme4 {
struct Tag {};
int g(Tag);
} // namespace acme4
namespace legacy4 {
struct A {
  friend int ::acme4::g(Tag);

private:
  int secret = 4;
};
} // namespace legacy4
int acme4::g(Tag) {
  legacy4::A a;
  return a.secret;
}

// 5. Trailing return type resolved in qualifier namespace.
namespace acme5 {
struct R {};
auto h(int) -> R;
} // namespace acme5
namespace legacy5 {
struct B {
  friend auto ::acme5::h(int) -> R;

private:
  int secret = 5;
};
} // namespace legacy5
auto acme5::h(int) -> R {
  legacy5::B b;
  (void)b.secret;
  return {};
}

// 6. noexcept-specifier operand resolved in qualifier namespace.
namespace acme6 {
constexpr bool NX = true;
void n() noexcept(NX);
} // namespace acme6
namespace legacy6 {
struct A {
  friend void ::acme6::n() noexcept(NX);

private:
  int secret = 6;
};
} // namespace legacy6
void acme6::n() noexcept(NX) {
  legacy6::A a;
  (void)a.secret;
}

// 7. Function template specialization parameter type resolved in qualifier
//    namespace.
namespace acme7 {
struct Tag {};
template <class T> int fs(T *);
} // namespace acme7
namespace legacy7 {
struct A {
  friend int ::acme7::fs<>(Tag *);

private:
  int secret = 7;
};
} // namespace legacy7
namespace acme7 {
template <class T> int fs(T *) {
  legacy7::A a;
  return a.secret;
}
} // namespace acme7
int x7 = acme7::fs((acme7::Tag *)nullptr);

// 8. Namespace-alias qualifier enters the aliased namespace's declarator scope.
namespace acme8 {
struct Tag {};
int g(Tag);
} // namespace acme8
namespace al8 = acme8;
namespace legacy8 {
struct A {
  friend int al8::g(Tag);

private:
  int secret = 8;
};
} // namespace legacy8
int acme8::g(Tag) {
  legacy8::A a;
  return a.secret;
}

// 9. Class-qualified friend with prior `friend struct MB;`: `X9::MB` does not
//    exist, so `struct MB` redeclares the hidden `legacy9::MB` in the enclosing
//    lexical namespace `legacy9`.
struct X9 {
  template <class T> int f(T *);
};
namespace legacy9 {
struct A {
  friend struct MB;
  friend int ::X9::f<>(struct MB *);

private:
  static const int s = 1;
};
struct MB {};
} // namespace legacy9
template <> int X9::f(legacy9::MB *) { return legacy9::A::s; }

// 10. Class-qualified friend without prior `friend struct MB;`: `struct MB` is
//     declared visibly in `legacy10`, not in `::`.
struct X10 {
  template <class T> int f(T *);
};
namespace legacy10 {
struct A {
  friend int ::X10::f<>(struct MB *);

private:
  static const int s = 2;
};
MB *visible_in_legacy10 = nullptr;
struct MB {};
} // namespace legacy10
template <> int X10::f(legacy10::MB *) { return legacy10::A::s; }

// 11. Non-friend out-of-line member and namespace template specializations
//     introducing a fresh elaborated tag after the declarator-id declare it in
//     the qualifier's enclosing namespace (`acme11`), matching Clang 19 & 22
//     (WP-4055).
namespace acme11 {
struct C {
  template <class T> static constexpr int m(T *) { return 1; }
};
template <class T> constexpr int f(T *) { return 1; }
} // namespace acme11
template <> constexpr int acme11::C::m(struct Fresh11A *) { return 11; }
template <> constexpr int acme11::f(struct Fresh11B *) { return 12; }
static_assert(acme11::C::m((acme11::Fresh11A *)nullptr) == 11);
static_assert(acme11::f((acme11::Fresh11B *)nullptr) == 12);

// 12. Class-qualified friend inside an out-of-line class definition: unwinds
//     the friend's qualifier (`O12::X`) back to `N12::C`, then stops in `N12`
//     (not `::` and not `O12`), matching GCC 14 (WP-3868 + WP-4055).
namespace O12 {
struct X {
  template <class T> int f(T *);
};
} // namespace O12
namespace N12 {
struct C;
}
struct N12::C {
  friend struct Hidden12;
  friend int ::O12::X::f<>(struct Hidden12 *);
  friend int ::O12::X::f<>(struct Fresh12 *);

private:
  static const int s = 12;
};
namespace N12 {
struct Hidden12 {};
Fresh12 *visible_in_n12 = nullptr;
struct Fresh12 {};
} // namespace N12
template <> int O12::X::f(N12::Hidden12 *) { return N12::C::s; }
template <> int O12::X::f(N12::Fresh12 *) { return N12::C::s; }
