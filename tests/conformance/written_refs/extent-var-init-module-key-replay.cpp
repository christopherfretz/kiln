// The initializer of `v` relies on a key of its module, `Y<int>`'s
// constructor (WP-5824, spec/ast.md §18.14.11). From the module's text `RV` is
// `cert=1`; from its declaration image it is `cert=0`
// (extent-var-init-module-key-image.cpp).
//@ module: extent_var_init_order_mod=Inputs/extent_var_init_order_mod.cppm
//@ two-step
//@ written-refs: extent-var-init-module-key-replay.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
import extent_var_init_order_mod;
template <class T> using RV = I<v<T>>;
template <class T> using RW = I<w<T>>;
using rv = RV<int>;
using rw = RW<int>;
static_assert(rv::n == 2 && rw::n == 2);
int a[sum];
static_assert(sizeof(a) == 4 * sizeof(int));
