// Variables of dependent type from a module's declaration image, instantiated in
// the module too (WP-5824, spec/ast.md §18.14.11): the importer's aliases
// are charged for the bodies the initializers run, `RE` over a body with
// nothing to charge is complete. The module's text and its image give the
// same verdicts (extent-var-init-module-replay.cpp has the same golden).
//@ module: extent_var_init_mod=Inputs/extent_var_init_mod.cppm
//@ two-step
//@ written-refs: extent-var-init-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import extent_var_init_mod;
template <class T> using RA = I<va<T>>;
template <class T> using RB = I<vb<T>>;
template <class T> using RC = I<vc<T>>;
template <class T> using RD = I<vd<T>>;
template <class T> using RE = I<ve<T>>;
using ra = RA<int>;
using rb = RB<int>;
using rc = RC<int>;
using rd = RD<int>;
using re = RE<int>;
template <class T> constexpr int i = va<int>;
template <class T> using RI = I<i<T>>;
using ri = RI<int>;
static_assert(ra::n == 2 && rb::n == 2 && rc::n == 2 && rd::n == 2 && re::n == 2 && ri::n == 2);
int a[sum];
static_assert(sizeof(a) == 10 * sizeof(int));
