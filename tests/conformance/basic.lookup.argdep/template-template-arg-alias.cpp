// C++26 [basic.lookup.argdep]/3.3 (C++23 /3.2), [temp.arg.template]/1:
// "the templates used as type template template arguments; and the classes of
// which any member templates used as type template template arguments are
// members." An alias template is a type template, so passing it as a type
// template template argument associates its innermost enclosing namespace (and
// inline-namespace chain) and, when a member template, its enclosing class
// (without looking through to the aliased template's namespace).
// Known Clang divergence: clang 19 and 22 restrict template template argument
// ADL to class templates only and ignore alias templates.
//@ expect: compile-ok
//@ xfail(clang): clang 19 and 22 restrict template template argument ADL to class templates (ignoring alias templates, [basic.lookup.argdep]/3.3)
namespace legacy {
template <class T> struct Box {};
template <class X> char pick(X);
} // namespace legacy

namespace alias_ns {
template <class T> using BoxAlias = legacy::Box<T>;
template <class X> short pick(X);
} // namespace alias_ns

namespace alias_inl {
inline namespace v1 {
template <class T> using InlAlias = T;
} // namespace v1
template <class X> long pick_inl(X);
} // namespace alias_inl

namespace host_ns {
struct Host {
  template <class T> using MemAlias = T;
  template <class X> friend short pick_friend(X);
};
template <class X> char pick_host(X);
} // namespace host_ns

namespace other {
template <template <class> class TT> struct WT {};
} // namespace other

int pick(...);
int pick_inl(...);
int pick_host(...);

// Namespace-scope alias template associates `alias_ns` (not `legacy`).
static_assert(__is_same(decltype(pick(other::WT<alias_ns::BoxAlias>{})), short));
// Inline-namespace alias template associates `alias_inl` and `v1`.
static_assert(__is_same(decltype(pick_inl(other::WT<alias_inl::v1::InlAlias>{})), long));
// Member alias template associates `host_ns` and `Host` (including hidden friends).
static_assert(__is_same(decltype(pick_host(other::WT<host_ns::Host::MemAlias>{})), char));
static_assert(__is_same(decltype(pick_friend(other::WT<host_ns::Host::MemAlias>{})), short));
