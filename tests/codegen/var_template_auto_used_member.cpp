// WP-6004: the control of var_template_auto_named_only.cpp's `Of`: of a `used`
// member template of a class template instance, what is odr-used is defined,
// and what only a decltype or a noexcept names is not.
template <class T> struct Of { template <int I> [[gnu::used]] static constexpr auto member = I; };
template <class T> using Unwanted = decltype(Of<T>::template member<1>);
Unwanted<int> *unwanted_pointer;
template <class T> void unwanted_noexcept() noexcept(noexcept(Of<T>::template member<2>)) {}
template void unwanted_noexcept<int>();
const int *wanted = &Of<int>::member<3>;
// The same for one with a written type, and for a `used` constant that is no
// template itself.
template <class T> struct Written {
  template <int I> [[gnu::used]] static constexpr int member = I;
  [[gnu::used]] static constexpr int asked = 4;
  [[gnu::used]] static constexpr int read = 5;
};
template <class T> int unwanted_written() { return sizeof(Written<T>::template member<1>) + sizeof(Written<T>::asked); }
int unwanted_use = unwanted_written<int>();
const int *wanted_written[] = {&Written<int>::member<2>, &Written<int>::read};
