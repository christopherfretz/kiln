// [basic.lookup.argdep]/3.2, [namespace.def]/7:
// 1. An alias template passed as a template template argument is not a class
//    template, so neither the alias template's namespace nor its aliased
//    template's namespace is associated.
// 2. An inline namespace wrapped in `extern "C++"` still associates its
//    enclosing namespace.
//@ expect: compile-ok
namespace legacy {
template <class T> struct Box {};
template <class X> char pick(X);
} // namespace legacy

namespace alias_ns {
template <class T> using BoxAlias = legacy::Box<T>;
template <class X> short pick(X);
} // namespace alias_ns

namespace other {
template <template <class> class TT> struct WT {};
} // namespace other

int pick(...);

// Concrete class template template-template argument associates `legacy`.
static_assert(__is_same(decltype(pick(other::WT<legacy::Box>{})), char));
// Alias template template-template argument associates neither `alias_ns` nor `legacy`.
static_assert(__is_same(decltype(pick(other::WT<alias_ns::BoxAlias>{})), int));

namespace ext_out {
extern "C++" {
inline namespace ev1 {
template <class T> struct EBox {};
} // namespace ev1
} // extern "C++"
long ext_adl(ev1::EBox<int>);
} // namespace ext_out

static_assert(__is_same(decltype(ext_adl(ext_out::ev1::EBox<int>{})), long));
