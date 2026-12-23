//@ std: c++20
//@ args: -Wno-unevaluated-expression
//@ skip(clang): captures these initializers outside an instantiated template only (docs/status/deviations.md)
// WP-5656, [expr.prim.lambda.capture]/7: whether a name in the initializer of an init-capture
// captures is decided as if the `typeid` around it were not there, so the closure around
// `typeid([m = n] { ... })` holds `n`, in an instantiated template as anywhere else. GCC
// agrees; clang 19 and 22 leave `n` out when they instantiate a template.
namespace std { class type_info { public: virtual ~type_info(); }; }
#define SIZES(...) \
  auto copy = [&](__VA_ARGS__) { (void)typeid([m = n] { return m; }); }; \
  auto ref = [&](__VA_ARGS__) { (void)typeid([&m = n] { return m; }); }; \
  auto sum = [&](__VA_ARGS__) { (void)typeid([m = n + 1] { return m; }); }; \
  static_assert(sizeof(copy) == sizeof(void *) && sizeof(ref) == sizeof(void *) && sizeof(sum) == sizeof(void *))
void function(int n) { SIZES(); }
void generic(int n) { SIZES(auto); }
template<class T> void in_template(int n) { SIZES(); }
template<class T> void dependent(T n) { SIZES(); }
template<class T> void generic_in_template(T n) { SIZES(auto); }
template void in_template<int>(int); template void dependent(int); template void generic_in_template(int);
