// WP-6004: the control of var_template_auto_named_only.cpp's `Of`: of a `used`
// member template of a class template instance, what is odr-used is defined,
// and what only a decltype or a noexcept names is not.
template <class T> struct Of { template <int I> [[gnu::used]] static constexpr auto member = I; };
template <class T> using Unwanted = decltype(Of<T>::template member<1>);
Unwanted<int> *unwanted_pointer;
template <class T> void unwanted_noexcept() noexcept(noexcept(Of<T>::template member<2>)) {}
template void unwanted_noexcept<int>();
const int *wanted = &Of<int>::member<3>;
