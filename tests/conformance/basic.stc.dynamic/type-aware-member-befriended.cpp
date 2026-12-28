// [class.friend]/1, P2719: a type-aware `operator new` of another class that
// a class befriends is not the class's own, so it needs no matching
// `operator delete` beside it (WP-5993).
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ args: -Wno-ext-cxx-type-aware-allocators
namespace std {
  template <class T> struct type_identity { typedef T type; };
  enum class align_val_t : __SIZE_TYPE__ {};
}
struct M {
  template <class T> void* operator new(std::type_identity<T>, __SIZE_TYPE__, std::align_val_t);
  template <class T> void operator delete(std::type_identity<T>, void*, __SIZE_TYPE__, std::align_val_t);
};
struct P {
  template <class T> friend void* M::operator new(std::type_identity<T>, __SIZE_TYPE__, std::align_val_t);
  int i;
};
P* f() { return new P; }
