// [temp.friend]/1, [namespace.udecl]/11: an unqualified friend class template
// in a class template follows a using-declaration in its enclosing namespace at
// instantiation (sibling namespace `using Q::X;` after `S`, and enclosed
// namespace `using M::X;` either before or after `S`), matching clang 19 and 22
// (WP-3781).
//@ expect: compile-ok

namespace Q { template<class> struct X; }
namespace N {
template<class T> class S { template<class> friend struct X; static constexpr int s = 5; };
using Q::X;
}
namespace Q { template<class U> struct X { static constexpr int v = N::S<U>::s; }; }
N::S<int> si;
static_assert(Q::X<int>::v == 5);

namespace EncBefore {
namespace M { template<class> struct X; }
using M::X;
template<class T> class S { template<class> friend struct X; static constexpr int s = 7; };
namespace M { template<class U> struct X { static constexpr int v = EncBefore::S<U>::s; }; }
S<int> si;
static_assert(M::X<int>::v == 7);
}

namespace EncAfter {
namespace M { template<class> struct X; }
template<class T> class S { template<class> friend struct X; static constexpr int s = 9; };
using M::X;
namespace M { template<class U> struct X { static constexpr int v = EncAfter::S<U>::s; }; }
S<int> si;
static_assert(M::X<int>::v == 9);
}
