// The initializer of `v` relies on a key of its module, `Y<int>`'s
// constructor (WP-5824, spec/ast.md §18.14.11). From the module's
// declaration image `RV` is `cert=0`: the importer runs the initializer while
// it builds the image, before the module's keys arrive. It over-reports:
// from the module's text `RV` is `cert=1`
// (extent-var-init-module-key-replay.cpp). `RW`, over a variable of type
// `int`, is `cert=1` in both.
//@ module: extent_var_init_order_mod=Inputs/extent_var_init_order_mod.cppm
//@ two-step
//@ written-refs: extent-var-init-module-key-image.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import extent_var_init_order_mod;
template <class T> using RV = I<v<T>>;
template <class T> using RW = I<w<T>>;
using rv = RV<int>;
using rw = RW<int>;
static_assert(rv::n == 2 && rw::n == 2);
int a[sum];
static_assert(sizeof(a) == 4 * sizeof(int));
