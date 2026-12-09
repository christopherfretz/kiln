#include "common.h"
// unqualified zero-argument template-id call: ADL has no associated namespaces
namespace n { struct X {}; template <class T> T &&g(); }
template <class T> T &&g() noexcept;
struct Fn { void operator()(n::X) const noexcept; };
template <class F, class T> constexpr bool nt(Tag) { return noexcept(declval<F>()(g<T>())); }
static_assert(nt<Fn, n::X>(Tag{}));
