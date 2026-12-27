//@ expect: run
//@ std: c++20
// WP-5674: [temp.inst]/7: more forms of a specialization used before its
// template's definition: thread_local, a type with a destructor only, a
// const object of a class with a constexpr constructor, an array of unknown
// bound, explicit instantiations, and a namespace-scope template declared
// `extern` whose definition has an initializer.
extern "C" [[noreturn]] void _Exit(int);
int made, gone, closed;
struct D { int id; D() : id(7) { ++made; } ~D() { ++gone; } };
struct Z { int id; ~Z() { ++closed; } };
struct K { int id = 6; constexpr K() {} };
struct M {
  template<class T> static thread_local T tls;
  template<class T> static T closing;
  template<class T> static const T constant;
  template<class T> static T open[];
  template<class T> static T after;
  template<class T> static T before;
};
template<class T> extern T outer;
template D M::before<D>;
int use() { return M::tls<D>.id + M::tls<int> + M::closing<Z>.id + M::constant<K>.id + M::open<D>[1].id + M::after<D>.id + M::before<D>.id + outer<D>.id; }
// Dynamic initialization of this one comes first, constant initialization
// of `M::constant<K>` before it ([basic.start.static]/2).
int early = M::constant<K>.id;
template<class T> thread_local T M::tls;
template<class T> T M::closing;
template<class T> const T M::constant;
template<class T> T M::open[2];
template<class T> T M::after;
template D M::after<D>;
template<class T> T M::before;
template<class T> T outer = T();
[[gnu::destructor]] static void balanced() { if (made != gone || closed != 1) _Exit(50); }
int main() {
  if (use() != 41 || early != 6) return 1;
  // tls, open[0], open[1], after, before, outer.
  return made == 6 ? 0 : 2;
}
