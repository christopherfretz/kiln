// [temp.local]/7-8, [basic.lookup.unqual]: in an out-of-line definition of a
// namespace-member template or a member of a class template outside its
// namespace, the declaration's template parameters hide members of the
// re-entered namespace(s) (and namespaces nominated by using-directives there)
// in parameters, trailing return types, default arguments, noexcept-specifiers,
// requires-clauses, initializers, and bodies. In contrast, a member of an
// enclosing class template (or its base) hides the class template's own
// template parameter inside class scope, while a member template's own template
// parameter hides the class's members.
//@ expect: run
//@ strict-diags
//@ std: c++20
//@ stdout: 0 42 5 6 7 8 0
//@ stdout: 3 4 7 4 1
//@ stdout: 5 6 42 4 80 80 80 40 1
//@ stdout: 9 4 1 42 84 7 5 102 7 7
#include <cstdio>

// 1. Exact repro and return / parameter / trailing return / noexcept /
//    requires / default-arg / body uses of T.
namespace legacy {
struct T {
  int v[10];
};
template <class T> T g(T);
template <class T> T g1(T x);
template <class T> auto g2(T x) -> T;
template <class T> T g3(T x) noexcept(sizeof(T) == sizeof(int));
template <class T> T g4(T x) requires (sizeof(T) == sizeof(int));
template <class T> T g5(T x = T{});
} // namespace legacy

template <class T> T legacy::g(T t) { return t; }
template <class T> T legacy::g1(T x) {
  T y = x;
  return sizeof(T) == sizeof(int) ? y : y + 1;
}
template <class T> auto legacy::g2(T x) -> T { return x; }
template <class T>
T legacy::g3(T x) noexcept(sizeof(T) == sizeof(int)) {
  return x;
}
template <class T>
T legacy::g4(T x) requires (sizeof(T) == sizeof(int)) {
  return x;
}
template <class T> T legacy::g5(T x) { return x; }

// 2. Out-of-line class-template member function, trailing return type, static
//    data member, and member template inside a namespace declaring T and U.
namespace cls_ns {
struct T {
  int v[10];
};
struct U {
  int v[12];
};
template <class T> struct C {
  T f(T x);
  auto f2(T x) -> T;
  static T s;
  template <class U> int m(U u);
};
} // namespace cls_ns

template <class T> T cls_ns::C<T>::f(T x) {
  T y = x;
  return sizeof(T) == sizeof(int) ? y : y + 1;
}
template <class T> auto cls_ns::C<T>::f2(T x) -> T { return x; }
template <class T> T cls_ns::C<T>::s = T{7};
template <class T> template <class U> int cls_ns::C<T>::m(U u) {
  return static_cast<int>(sizeof(T) * 10 + sizeof(u));
}

// 3. Member template of a class whose own member is named T / N: the member
//    template's own template parameter hides the class member. And a class
//    template whose base has member U inside a namespace with member T:
//    template param T hides namespace T, while base member U hides class
//    template param U in class scope.
struct OwnMember {
  struct T {
    int v[10];
  };
  static constexpr int N = 99;
  template <class T> T f(T x);
  template <class T> auto g(T x) -> T;
  template <int N> int h();
};
template <class T> T OwnMember::f(T x) {
  return sizeof(T) == sizeof(int) ? x : x + 1;
}
template <class T> auto OwnMember::g(T x) -> T { return x; }
template <int N> int OwnMember::h() { return N; }

namespace combo {
struct T {
  int v[10];
};
struct Base {
  struct U {
    int v[20];
  };
};
template <class T, class U> struct D : Base {
  int f();
  int g(U x);
  auto h() -> U;
};
struct Base2 {
  struct T {
    int v[10];
  };
  struct U {
    int v[20];
  };
};
template <class T> struct S : Base2 {
  template <class U> int m(U u);
};
} // namespace combo

template <class T, class U> int combo::D<T, U>::f() {
  return static_cast<int>(sizeof(T) * 100 + sizeof(U));
}
template <class T, class U> int combo::D<T, U>::g(U x) {
  return static_cast<int>(sizeof(x));
}
template <class T, class U> auto combo::D<T, U>::h() -> U { return U{}; }
template <class T> template <class U> int combo::S<T>::m(U u) {
  return static_cast<int>(sizeof(T) * 100 + sizeof(u));
}

// 4. Nested namespaces (`a::b::g`).
namespace a {
struct U {
  int v[10];
};
namespace b {
struct T {
  int v[10];
};
template <class T> T g1(T);
template <class T, class U> int g2(T, U);
} // namespace b
} // namespace a

template <class T> T a::b::g1(T t) {
  return sizeof(T) == sizeof(int) ? t : t + 1;
}
template <class T, class U> int a::b::g2(T, U) {
  return static_cast<int>(sizeof(T) * 10 + sizeof(U));
}

// 5. Non-type template parameter named like a namespace variable, variable
//    template initializer, using-directive in namespace, and template template
//    parameter.
namespace other {
struct T {
  int v[10];
};
constexpr int N = 99;
} // namespace other

namespace nttp_ns {
using namespace other;
constexpr int N = 99;
template <class> struct TT {
  static constexpr int v = 99;
};
struct N2 {
  static constexpr int v = 99;
};
namespace T2 {
constexpr int v = 99;
}
template <int N> int h();
template <int N> int h_def(int x = N);
template <int N> extern int var;
template <class T> T udir_g(T t);
template <int N2> int nns_nttp();
template <class T2> int nns_type();
template <template <class> class TT> int ttp_f();
} // namespace nttp_ns

template <int N> int nttp_ns::h() { return N; }
template <int N> int nttp_ns::h_def(int x) { return x + N; }
template <int N> int nttp_ns::var = N;
template <class T> T nttp_ns::udir_g(T t) {
  return sizeof(T) == sizeof(int) ? t : t + 1;
}
template <int N2> int nttp_ns::nns_nttp() { return N2::v + N2; }
template <class T2> int nttp_ns::nns_type() { return T2::v; }
template <template <class> class TT> int nttp_ns::ttp_f() {
  return TT<int>::v;
}

template <class> struct MyTT {
  static constexpr int v = 7;
};
struct MyT2 {
  static constexpr int v = 7;
};

int main() {
  static_assert(noexcept(legacy::g3(1)));
  std::printf("%d %d %d %d %d %d %d\n", legacy::g(0), legacy::g(42),
              legacy::g1(5), legacy::g2(6), legacy::g3(7), legacy::g4(8),
              legacy::g5<int>());

  cls_ns::C<int> c;
  int cm = c.m('x');
  std::printf("%d %d %d %d %d\n", c.f(3), c.f2(4), cls_ns::C<int>::s, cm / 10,
              cm % 10);

  OwnMember om;
  combo::D<int, char> d;
  int df = d.f();
  int sm = combo::S<int>{}.m('a');
  std::printf("%d %d %d %d %d %d %d %d %d\n", om.f(5), om.g(6), om.h<42>(),
              df / 100, df % 100, d.g(combo::Base::U{}),
              static_cast<int>(sizeof(d.h())), sm / 100, sm % 100);

  int ab2 = a::b::g2(1, 'z');
  std::printf("%d %d %d %d %d %d %d %d %d %d\n", a::b::g1(9), ab2 / 10,
              ab2 % 10, nttp_ns::h<42>(), nttp_ns::h_def<42>(),
              nttp_ns::var<7>, nttp_ns::udir_g(5), nttp_ns::nns_nttp<3>(),
              nttp_ns::nns_type<MyT2>(), nttp_ns::ttp_f<MyTT>());
}
