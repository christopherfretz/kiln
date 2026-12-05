// [class.pre]/3, [basic.scope.scope]/7, [namespace.udecl]/2 (WP-4555).
// The using-declarations make the names visible but keep their target scopes.
//@ std: c++20
//@ verify
//@ oracle: none
//@ skip(clang): Clang 19 and 22 accept definitions through using-declarations
//@ skip(gcc): GCC 16.1 accepts definitions through using-declarations

namespace N {
  namespace M { struct S; template<class> struct Primary; }
  using M::S;
  using M::Primary;
}

struct N::S *reference;
N::Primary<int> *template_reference;
struct N::S {}; // expected-error {{out-of-line definition of 'S' does not match any declaration in namespace 'N'}}
template<class T> struct N::Primary {}; // expected-error {{out-of-line definition of 'Primary' does not match any declaration in namespace 'N'}}

// A rejected definition has not completed or replaced the original class.
struct N::M::S { static constexpr int value = 1; };
template<class T> struct N::M::Primary { static constexpr int value = 2; };
static_assert(N::S::value == 1 && N::Primary<int>::value == 2);

namespace Source { struct C; }
namespace Destination {
  namespace Other { struct C { static constexpr int value = 3; }; }
  using namespace Other;
  using Source::C;
}
struct Destination::C {}; // expected-error {{out-of-line definition of 'C' does not match any declaration in namespace 'Destination'}}
struct Source::C { static constexpr int value = 4; };
static_assert(Destination::C::value == 4 && Destination::Other::C::value == 3);
