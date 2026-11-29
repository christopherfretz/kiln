// The written-reference table (spec/ast.md §18, §18.9, §18.14): member
// using-declarations in templates keep `found=` on the pattern entries,
// per-specialization `SpecRef` rows, and keyed `SubstRef` rows across every
// member-access form: dependent bases (`using Base<T>::m;`, an
// `UnresolvedUsingValue` before instantiation; `using typename Base<T>::Ty;`,
// an `UnresolvedUsingTypename`), non-dependent bases in class templates,
// member function templates, static member variable/function templates, member
// class/alias templates, nested types and enumerators, dependent member
// accesses `x.m` / `px->m` / `(&x)->m` / `x.X::m` / `&X::m`, overloaded member
// functions, and anonymous-union `IndirectField`s. `Direct` is the control
// with no using-declarations.
//@ written-refs: member-using-shadow-template.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class T>
struct Base {
  using Ty = T;
  struct Inner { T v; };
  enum E { EV = 1 };
  T m;
  int g() { return 1; }
  int h() { return 2; }
  static inline int s = 0;
  union { T u; };
  template <class U> int mt(U) { return 4; }
  template <class U> static int smt(U) { return 5; }
  template <class U> static constexpr int vt = 6;
  template <class U> struct NT { U v; };
  template <class U> using AT = U *;
};

template <class T>
struct DT : Base<T> {
  using typename Base<T>::Ty;
  using typename Base<T>::Inner;
  using typename Base<T>::E;
  using Base<T>::EV;
  using Base<T>::m;
  using Base<T>::g;
  using Base<T>::h;
  using Base<T>::s;
  using Base<T>::u;
  using Base<T>::mt;
  using Base<T>::smt;
  using Base<T>::vt;
  using Base<T>::NT;
  using Base<T>::AT;
  int h(int) { return 3; }

  int f() {
    Ty a = 1;
    typename DT::Ty b = 2;
    Inner in{1};
    typename DT::Inner in2{2};
    E e = EV;
    typename DT::E e2 = DT::EV;
    auto pm = &DT::m;
    auto pg = &DT::g;
    int (DT::*ph0)() = &DT::h;
    int (DT::*ph1)(int) = &DT::h;
    auto pmt = &DT::template mt<int>;
    auto psmt = &DT::template smt<int>;
    return a + b + in.v + in2.v + e + e2
         + m + this->m + DT::m
         + g() + this->g() + DT::g()
         + h() + h(1) + this->h() + this->h(1) + DT::h() + DT::h(1)
         + s + this->s + DT::s
         + u + this->u + DT::u
         + mt(1) + this->mt(1) + this->template mt<int>(1) + DT::mt(1) + DT::template mt<int>(1)
         + smt(1) + this->smt(1) + this->template smt<int>(1) + DT::smt(1) + DT::template smt<int>(1)
         + this->template vt<int> + DT::template vt<int> + this->EV
         + (this->*pm) + (this->*pg)() + (this->*ph0)() + (this->*ph1)(1)
         + (this->*pmt)(1) + psmt(1);
  }
};

struct NB {
  using Ty = int;
  int m;
  int g() { return 1; }
  int h() { return 2; }
  template <class U> int mt(U) { return 4; }
  template <class U> static constexpr int vt = 6;
};

template <class T>
struct NBD : NB {
  using NB::Ty;
  using NB::m;
  using NB::g;
  using NB::h;
  using NB::mt;
  using NB::vt;
  int h(int) { return 3; }

  int f(T x) {
    Ty a = 1;
    NBD::Ty b = 2;
    auto pm = &NBD::m;
    int (NBD::*ph0)() = &NBD::h;
    int (NBD::*ph1)(int) = &NBD::h;
    return a + b + m + this->m + NBD::m
         + g() + this->g() + NBD::g()
         + h() + h(1) + this->h() + this->h(1) + NBD::h() + NBD::h(1)
         + mt<T>(x) + this->mt<T>(x) + vt<T> + NBD::vt<T> + this->vt<T>
         + (this->*pm) + (this->*ph0)() + (this->*ph1)(1);
  }
};

struct NonTmpl : NB {
  using NB::h;
  int h(int) { return 3; }
  template <class U>
  int tf(U) {
    int (NonTmpl::*p)() = &NonTmpl::h;
    int (NonTmpl::*q)(int) = &NonTmpl::h;
    return (this->*p)() + (this->*q)(1);
  }
};

struct Direct : NB {
  int h(int) { return 3; }
};

template <class X>
int use_dep(X x, X *px) {
  typename X::Ty a = 1;
  auto pm = &X::m;
  auto pg = &X::g;
  int (X::*ph0)() = &X::h;
  int (X::*ph1)(int) = &X::h;
  auto pmt = &X::template mt<int>;
  return a + x.m + px->m + (&x)->m + x.X::m + px->X::m
       + x.g() + px->g() + x.h() + x.h(1) + px->h() + px->h(1)
       + x.mt(1) + x.template mt<int>(1) + px->mt(1) + px->template mt<int>(1)
       + x.template vt<int> + px->template vt<int> + X::template vt<int>
       + (x.*pm) + (x.*pg)() + (x.*ph0)() + (x.*ph1)(1) + (x.*pmt)(1);
}

template <class X>
int use_dep_types(X x, X *px) {
  typename X::Ty a = X::EV;
  typename X::Inner in{1};
  typename X::E e = X::EV;
  typename X::template NT<int> nt{1};
  typename X::template AT<int> at = nullptr;
  return a + in.v + e + nt.v + (at == nullptr) + x.EV + px->EV;
}

template <class X>
int use_direct(X x, X *px) {
  typename X::Ty a = 1;
  auto pm = &X::m;
  auto pg = &X::g;
  return a + x.m + px->m + x.X::m + px->X::m
       + x.g() + px->g() + x.h(1) + px->h(1)
       + x.template mt<int>(1) + x.template vt<int> + X::template vt<int>
       + (x.*pm) + (x.*pg)();
}

template <class X> X make();
template <class X, class = void> struct HasField {
  static constexpr int v = 0;
};
template <class X> struct HasField<X, decltype(void(make<X>().m))> {
  static constexpr int v = 1;
};

static_assert(HasField<DT<int>>::v == 1);
static_assert(HasField<NBD<int>>::v == 1);
static_assert(HasField<Direct>::v == 1);

int run() {
  DT<int> dt{};
  NBD<int> nbd{};
  Direct dir{};
  return dt.f() + nbd.f(1) + NonTmpl{}.tf(1)
       + use_dep(dt, &dt) + use_dep_types(dt, &dt)
       + use_dep(nbd, &nbd)
       + use_direct(dir, &dir);
}
