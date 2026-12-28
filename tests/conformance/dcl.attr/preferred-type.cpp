// clang extension preferred_type ([dcl.attr.grammar]/6, a vendor
// attribute) on a bit-field: any type-id is an argument. A dependent one is
// accepted in the template and never substituted, so an argument without
// the member type is no error in the instantiation either; an `enum` or
// `struct` type introduced earlier in the class is found.
//@ expect: compile-ok
#if !__has_attribute(preferred_type) || !__has_cpp_attribute(clang::preferred_type)
#error preferred_type is known
#endif
#define PREFERRED(T) __attribute__((preferred_type(T)))
namespace n {
enum class E { a };
template <class T> struct Box { typedef T type; };
}
struct S {
  enum Member { x };
  __attribute__((preferred_type(n::E))) unsigned a : 1;
  [[clang::preferred_type(::n::Box<bool>::type)]] unsigned b : 1;
  unsigned c [[clang::preferred_type(Member)]] : 1;
  unsigned d : 1 __attribute__((__preferred_type__(S::Member)));
  PREFERRED(decltype(n::E::a)) unsigned e : 1;
  PREFERRED(const enum Member) unsigned f : 1, g : 1;
  PREFERRED(int (*)(n::E)) unsigned h : 1;
};
template <class T, class... Ts> struct D {
  enum Own { y };
  PREFERRED(T) unsigned a : 1;
  PREFERRED(typename T::type) unsigned b : 1;
  [[clang::preferred_type(typename n::Box<T>::type)]] unsigned c : 1;
  [[clang::preferred_type(Own)]] unsigned d : 1;
  [[clang::preferred_type(Ts)]] unsigned e : 1;
};
D<n::Box<int>, int, bool> with_type;
D<int> without_type;
static_assert(sizeof(S) == sizeof(unsigned) && sizeof(D<int>) == sizeof(unsigned));
