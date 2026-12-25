// WP-5674: [temp.inst]/7, [temp.point]/7: a specialization used before its
// template's definition, which has no initializer, is default-initialized at
// the end of the unit: linkage, comdat, guard, and the start-up functions'
// names and places in `llvm.global_ctors`.
struct D { int id; D(); ~D(); };
struct C { int id; C(); };
struct K { int id = 6; constexpr K() {} };
struct M {
  template<class T> static T m;
  template<class T> static T n;
  template<class T> static T a[2];
  template<class T> static const T k;
  template<class T> static thread_local T t;
  template<class T> static T p;
  template<class T> static T p<T *>;
  template<class T> static T named;
  template<class T> static const T undefined;
};
template<class U> struct S { static U s; template<class T> static T m; };
// No definition at the end of the unit: an external declaration, as in
// clang, since a namespace-scope `extern` template's use does not wait.
template<class T> extern T outer;
template<class T> extern T outer_init;
C before;
int use() {
  return M::m<D>.id + M::n<C>.id + M::a<C>[1].id + M::t<D>.id + M::p<D *>.id + S<D>::s.id +
         S<int>::m<C>.id + outer<C>.id + outer_init<C>.id + M::undefined<int>;
}
// Its address: kiln reads a constant member of a `const` template variable at
// compile time, clang loads it.
const K *constant() { return &M::k<K>; }
unsigned long size = sizeof(M::named<D>);
template<class T> T M::m;
template<class T> T M::n;
template<class T> T M::a[2];
template<class T> const T M::k;
template<class T> thread_local T M::t;
template<class T> T M::p<T *>;
template<class T> T M::named;
template<class T> const T M::undefined;
template<class U> U S<U>::s;
template<class U> template<class T> T S<U>::m;
template<class T> T outer;
template<class T> T outer_init = T();
C after;
int again() { return M::m<D>.id + outer<C>.id; }
