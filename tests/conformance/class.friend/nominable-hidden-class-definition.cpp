// WP-4599, [class.pre]/3 and [basic.scope.scope]/7.
//@ std: c++20
//@ expect: compile-ok

namespace N {
struct Holder {
private:
  static constexpr int key = 7;
  friend struct S;
  template<class> friend struct T;
};

template<class> struct TemplateHolder { friend struct U; };
}
namespace Alias = N;

struct N::S { static constexpr int key = Holder::key; };
template<class U> struct Alias::T { static constexpr int key = Holder::key; };
struct N::U {};
static_assert(N::S::key == 7 && N::T<int>::key == 7);
static_assert(sizeof(N::U) == 1);

namespace Else { struct S; }
namespace M {
using namespace Else;
struct Holder { friend struct S; };
}
struct M::S {};
template<class T> concept Complete = requires { sizeof(T); };
static_assert(Complete<M::S> && !Complete<Else::S>);
