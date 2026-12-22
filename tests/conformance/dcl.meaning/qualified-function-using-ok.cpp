// [dcl.meaning.general]/3, [basic.scope.scope]/7: valid qualified function and
// template declarations/definitions in the presence of using-declarations,
// inline namespaces, namespace aliases, using-directives, classes, friends,
// and extern "C" redeclarations (WP-4597).
//@ expect: run
//@ std: c++20
//@ args: -Wno-inline-namespace-reopened-noninline

namespace acme {
  struct C { int v; };
  namespace sub { int f(C &); }
  template<class T> int h(T x) { return int(x); }
  struct S {
    static int m;
    int g();
    template<class T> int mt(T);
  };
}
namespace old {
  using ::acme::C;
  using ::acme::S;
  using ::acme::h;
  template<class T> int h(T, T);
  int own_ovl(char);
}
namespace old::sub { using ::acme::sub::f; }

// 1. Definition in target's own namespace + call through using-declaration.
int acme::sub::f(C &c) { return c.v + 1; }

// 2. Definition through namespace alias.
namespace al = acme::sub;
namespace acme::sub { int via_alias(int); }
int al::via_alias(int x) { return x + 2; }

// 3. Definition in reopened namespace reached by using-directive.
namespace udir_reopen {
  namespace inner { int k(int); }
  using namespace inner;
}
int udir_reopen::inner::k(int x) { return x + 3; }

// 4. Multi-level inline namespace + inline namespace reopened non-inline.
namespace Inl {
  inline namespace v1 {
    inline namespace v2 {
      int a(int);
      template<class T> int t1(T);
    }
  }
}
namespace Inl {
  namespace v1 {
    int b(int);
    template<class T> int t2(T);
  }
}
int Inl::a(int x) { return x + 4; }
int Inl::b(int x) { return x + 5; }
template<> int Inl::t1<int>(int x) { return x + 6; }
template<> int Inl::t2<int>(int x) { return x + 7; }

// 5. Inline namespace member declared before using-declaration of same name.
namespace SrcOrd { int external(); }
namespace OrdOk {
  inline namespace I { int external(); }
  using SrcOrd::external;
}
int OrdOk::external() { return 8; }

// 6. New overload added beside a using-declaration (<cstdlib>/<cmath> shape).
int base_ovl(int x) { return x; }
namespace std2 {
  using ::base_ovl;
  long base_ovl(long x) { return x + 9; }
}

// 7. Own overload beside a using-declaration in the same namespace.
int old::own_ovl(char c) { return int(c); }

// 8. Out-of-line members of a class named through a using-declaration or alias.
int old::S::m = 10;
int old::S::g() { return m + 1; }
template<class T> int old::S::mt(T x) { return int(x) + 2; }
template<> int old::S::mt<int>(int x) { return x + 12; }
using AliasS = acme::S;
namespace acme { struct S2 { int q(); }; }
using AliasS2 = acme::S2;
int AliasS2::q() { return 13; }

// 9. Redundant using-declarations in same namespace and for inline namespace.
namespace Redund {
  int same_ns();
  using Redund::same_ns;
  inline namespace v1 {
    int inl_fn();
    template<class T> int inl_tmpl(T x) { return int(x) + 1; }
  }
  using v1::inl_fn;
  using v1::inl_tmpl;
}
int Redund::same_ns() { return 14; }
int Redund::inl_fn() { return 15; }
template<> int Redund::inl_tmpl<int>(int x) { return x + 16; }
template int Redund::inl_tmpl<long>(long);

// 10. Explicit specialization of own template alongside using-declaration.
template<> int old::h<int>(int a, int b) { return a + b; }

// 11. Friend definition.
namespace Fr {
  struct Tag {
    friend int fr_fn(Tag) { return 17; }
  };
}

// 12. extern "C" unqualified redeclaration inside namespace with using,
// and qualified definition when namespace also declares its own extern "C".
extern "C" int cf_ok(int);
namespace ExtCOk {
  using ::cf_ok;
  extern "C" int cf_ok(int);
}
namespace ExtCOk2 {
  extern "C" int cf_ok(int);
  using ::cf_ok;
}
int ExtCOk2::cf_ok(int x) { return x + 18; }

// 13. using-enum control.
enum class Color { Red = 19 };
namespace WithUsingEnum {
  using enum Color;
  int pick();
}
int WithUsingEnum::pick() { return int(Red); }

int main() {
  acme::C c{1};
  acme::S s;
  AliasS2 s2;
  int sum = 0;
  sum += old::sub::f(c);             // 2
  sum += al::via_alias(1);           // 3
  sum += udir_reopen::k(1);          // 4
  sum += Inl::a(1);                  // 5
  sum += Inl::b(1);                  // 6
  sum += Inl::t1<int>(1);            // 7
  sum += Inl::t2<int>(1);            // 8
  sum += OrdOk::I::external();       // 8
  sum += int(std2::base_ovl(1L));    // 10
  sum += old::own_ovl('\x01');       // 1
  sum += s.g();                      // 11
  sum += s.mt(1);                    // 13
  sum += s.mt(1.0);                  // 3
  sum += s2.q();                     // 13
  sum += Redund::same_ns();          // 14
  sum += Redund::inl_fn();           // 15
  sum += Redund::inl_tmpl<int>(1);   // 17
  sum += Redund::inl_tmpl<long>(1L); // 2
  sum += old::h<int>(2, 3);          // 5
  sum += fr_fn(Fr::Tag{});           // 17
  sum += ExtCOk::cf_ok(1);           // 19
  sum += WithUsingEnum::pick();      // 19
  return sum != 202;
}
