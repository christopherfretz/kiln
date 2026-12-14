// [temp.alias]/3, spec/sema-templates.md §3.1 (WP-5245). The canonical
// argument of each variable template is void. Function template signatures
// retain the reference to that specialization in the Itanium encoding of a
// non-type argument, a sizeof operand, and a decltype operand.

template <class...> using void_t = void;
namespace ns {
template <class> constexpr bool value = false;
template <class> int var = 0;
} // namespace ns

template <bool> struct Select {};
template <int> struct I {};
struct HasType { using member = int; };

template <class T> void f(T, Select<ns::value<void_t<typename T::member>>>*) {}
template <class T> void f5(T, I<sizeof(ns::var<void_t<typename T::member>>)>*) {}
template <class T> auto h(T) -> decltype(ns::value<void_t<typename T::member>>) {
  return false;
}

void use() {
  f(HasType{}, nullptr);
  f5(HasType{}, nullptr);
  h(HasType{});
}
