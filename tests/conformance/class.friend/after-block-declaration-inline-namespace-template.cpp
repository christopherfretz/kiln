// [basic.scope.scope]/4: the friend of a class template, qualified by a
// namespace, redeclares the function a block of an inline namespace declared; a
// function of the enclosing namespace with another return type is another one.
// clang accepts this, too; g++ 14 and 16.1 reject the second declaration of
// `h` ("ambiguating new declaration"), but not after the friend of a class that
// is no template. WP-5751.
//@ std: c++20
//@ strict-diags
struct A {};
namespace a { inline namespace i { void f() { int h(A); } } }
namespace a { template <class T> struct S : A { friend int a::h(A); }; S<int> v; }
namespace a { void k() { long h(A); } }
namespace a { long h(A); }
