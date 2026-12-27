// [namespace.udecl]/1, [dcl.type.elab]/2: `a` nominates one namespace with a
// class and another one with a typedef-name for it. clang refuses
// `using a::S;`; kiln does not check it. Beside a using-declaration of the
// class alone, `struct S` is the class: both names mean it. A typedef-name
// for another type is refused.
//@ std: c++17
//@ expect: compile-ok
//@ skip(clang): clang 22 and 19 refuse the using-declaration `using a::S;`
namespace N { struct S {}; }
namespace M { typedef N::S S; }
namespace a { using namespace N; using namespace M; }
int f() {
  using N::S;
  using a::S;
  struct S *p = nullptr;
  static_assert(__is_same(decltype(p), N::S *), "");
  return !p;
}
