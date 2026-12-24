// The trivially copyable / trivial matrix (WP-1452), part 4: rows where
// neither clang 19/22 nor GCC 16.1 follows the text and kiln does.
// [class.prop]/2: `K3<true>`'s only eligible-by-constraints default
// constructor is deleted, so it has no eligible one; `N`'s deleted
// `N(...)` is not eligible, its `N() = default` is, so `N` is trivial.
//@ skip(clang): clang 19/22 count deleted default constructors as eligible
//@ skip(gcc): GCC 16.1 counts deleted default constructors as eligible
//@ strict-diags
#include "Inputs/trivially-copyable-classes.h"

// TRIV: __is_trivial(T) ([class.prop]/2)
static_assert(!TRIV(K3<true>)); static_assert(TRIV(N));

// POD: __is_pod(T) ([depr.meta.types]/4)
static_assert(!POD(K3<true>));
