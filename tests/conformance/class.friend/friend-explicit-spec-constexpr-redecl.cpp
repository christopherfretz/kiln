// [dcl.constexpr]/1, [temp.expl.spec]: a friend that names an explicit
// specialization declared before it agrees with it on `constexpr` and
// `consteval` when its class is no part of a template (an explicit
// specialization of a class template is no part of one either): a free
// function, a member, a constructor and a conversion function, with a
// template-id or deduced (clang 19/22 and GCC 13/14/16 reject each). There
// /1 contradicts [temp.friend]/8, which forbids the specifier. The same
// friend before it, or one that writes what it writes, is accepted, as one
// in a class template (friend-explicit-spec-constexpr-class-template-run.cpp).
// WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(gcc): GCC 13/14/16 also reject the friends that differ from the template before the explicit specialization
//@ diag: 63:14 error "non-constexpr declaration of 'f<int>' follows constexpr declaration"
//@ diag: 55:27 note "previous declaration is here"
//@ diag: 64:24 error "constexpr declaration of 'g<int>' follows non-constexpr declaration"
//@ diag: 56:17 note "previous declaration is here"
//@ diag: 65:14 error "non-constexpr declaration of 'now<int>' follows consteval declaration"
//@ diag: 57:27 note "previous declaration is here"
//@ diag: 66:17 error "non-constexpr declaration of 'm<int>' follows constexpr declaration"
//@ diag: 58:30 note "previous declaration is here"
//@ diag: 67:17 error "non-constexpr declaration of 'm<int>' follows constexpr declaration"
//@ diag: 58:30 note "previous declaration is here"
//@ diag: 68:27 error "constexpr declaration of 'n<int>' follows non-constexpr declaration"
//@ diag: 59:20 note "previous declaration is here"
//@ diag: 69:27 error "constexpr declaration of 'n<int>' follows non-constexpr declaration"
//@ diag: 59:20 note "previous declaration is here"
//@ diag: 70:13 error "non-constexpr declaration of 'B<int>' follows constexpr declaration"
//@ diag: 60:26 note "previous declaration is here"
//@ diag: 71:13 error "non-constexpr declaration of 'operator int *<int>' follows constexpr declaration"
//@ diag: 61:26 note "previous declaration is here"
//@ diag: 76:14 error "non-constexpr declaration of 'f<int>' follows constexpr declaration"
//@ diag: 55:27 note "previous declaration is here"

template <class T> constexpr int f(T x) { return x; }
template <class T> constexpr int g(T x) { return x; }
template <class T> consteval int now(T x) { return x; }
struct B {
  int v;
  template <class T> constexpr B(T x) : v(x) {}
  template <class T> constexpr operator T *() const { return nullptr; }
  template <class T> constexpr int m(T x) const { return x; }
  template <class T> constexpr int n(T x) const { return x; }
};
struct Before { // accepted: no explicit specialization yet
  friend int f<int>(int);
  friend constexpr int g<int>(int);
  friend int now<int>(int);
  friend int B::m<int>(int) const;
  friend constexpr int B::n(int) const;
  friend B::B(int);
  friend B::operator int *() const;
};
template <> constexpr int f<int>(int x) { return x + 1; }
template <> int g<int>(int x) { return x + 1; }
template <> consteval int now<int>(int x) { return x + 1; }
template <> constexpr int B::m<int>(int x) const { return x + 1; }
template <> int B::n<int>(int x) const { return x + 1; }
template <> constexpr B::B(int x) : v(x + 1) {}
template <> constexpr B::operator int *() const { return nullptr; }
struct Differs {
  friend int f<int>(int);
  friend constexpr int g<>(int);
  friend int now<int>(int);
  friend int B::m<int>(int) const;
  friend int B::m(int) const;
  friend constexpr int B::n<int>(int) const;
  friend constexpr int B::n(int) const;
  friend B::B(int);
  friend B::operator int *() const;
  friend int f<long>(long); // valid: not explicitly specialized
};
template <class T> struct Spec;
template <> struct Spec<int> {
  friend int f<int>(int);
};
struct Same { // accepted (against [temp.friend]/8 with a specifier)
  friend constexpr int f<int>(int);
  friend int g<int>(int);
  friend consteval int now<int>(int);
  friend constexpr int B::m(int) const;
  friend int B::n<int>(int) const;
  friend constexpr B::B(int);
  friend constexpr B::operator int *() const;
};
static_assert(f(5) == 6 && now(5) == 6 && B(5).v == 6);
