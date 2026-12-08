// [basic.lookup.argdep]/3.3 (C++23 /3.2), [namespace.def]/7:
// 1. A class template passed as a type template template argument associates
//    its innermost enclosing namespace.
// 2. An inline namespace wrapped in `extern "C++"` still associates its
//    enclosing namespace.
//@ expect: compile-ok
namespace legacy {
template <class T> struct Box {};
template <class X> char pick(X);
} // namespace legacy

namespace other {
template <template <class> class TT> struct WT {};
} // namespace other

int pick(...);

static_assert(__is_same(decltype(pick(other::WT<legacy::Box>{})), char));

namespace ext_out {
extern "C++" {
inline namespace ev1 {
template <class T> struct EBox {};
} // namespace ev1
} // extern "C++"
long ext_adl(ev1::EBox<int>);
} // namespace ext_out

static_assert(__is_same(decltype(ext_adl(ext_out::ev1::EBox<int>{})), long));
