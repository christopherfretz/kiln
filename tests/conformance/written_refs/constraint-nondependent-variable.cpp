// A constraint that names a variable specialization without a template
// parameter reads it when the partial specialization is matched
// ([temp.spec.partial.match]/2): its satisfaction key leads to the variable,
// and every key above it is there (WP-5599).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: constraint-nondependent-variable.refs
template <class T> struct isp { static constexpr bool value = false; };
template <class T> constexpr bool isp_v = isp<T>::value;
template <class T> constexpr bool dc = __is_constructible(T);
template <class T, class C> struct F { F() = delete; };
template <class C> struct F<char, C> { F() = default; };
template <class T, class C> requires isp_v<unsigned long> struct F<T *, C> { F() {} };
constexpr bool a = dc<F<char, char>>;
template <class T> int g() { if constexpr (dc<F<T, char>>) return 1; return 0; }
int b = g<int>() + g<short *>() + g<char>();
