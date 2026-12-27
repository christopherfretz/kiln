export module attr_preferred_type_mod;
#define PREFERRED(T) __attribute__((preferred_type(T)))
export namespace sys {
enum class kind { a, b };
template <class T> struct Box { typedef T type; };
template <class T> struct Via { typedef typename Box<T>::type type; };
struct holder {
  enum Member { x };
  __attribute__((preferred_type(kind))) unsigned a : 3;
  [[clang::preferred_type(sys::kind)]] unsigned b : 3;
  PREFERRED(kind) unsigned c : 3, d : 3;
  unsigned e : 1 __attribute__((__preferred_type__(Member)));
  PREFERRED(::sys::Via<kind>::type) unsigned f : 3;
};
template <class T> struct Pattern {
  PREFERRED(T) unsigned a : 1;
  PREFERRED(typename T::type) unsigned b : 1;
  [[clang::preferred_type(kind)]] unsigned c : 1;
};
}
