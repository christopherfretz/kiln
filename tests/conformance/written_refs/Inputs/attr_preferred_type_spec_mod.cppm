export module attr_preferred_type_spec_mod;
#define PREFERRED(...) __attribute__((preferred_type(__VA_ARGS__)))
export namespace sys {
enum class kind { a, b };
template <class T> struct Box { typedef T type; };
template <class T> struct Via { typedef typename Box<T>::type type; static constexpr int size = 2; };
template <class T> using Of = typename Via<T>::type;
int pick(int);
struct holder {
  PREFERRED(::sys::Via<kind>::type) unsigned a : 3;
  PREFERRED(int[Via<char>::size]) unsigned b : 3;
  [[clang::preferred_type(Of<long>)]] unsigned c : 3;
  PREFERRED(int[sizeof(Via<short>)]) unsigned d : 3;
};
template <class T> struct Pattern {
  PREFERRED(typename Via<decltype(pick(0))>::type) unsigned a : 1;
  PREFERRED(decltype([](auto x) { return pick(x); }(0))) unsigned b : 1;
  T c;
};
}
