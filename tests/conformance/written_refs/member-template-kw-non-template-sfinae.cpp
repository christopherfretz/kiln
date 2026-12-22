// Failed written-reference rows for `p->template name<...>` on a concrete
// non-template member in SFINAE preserve both `found=` and `naming=` across
// member functions, data members (direct and using-declared), static members,
// enumerators, typedefs, and nested classes (WP-5530).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: member-template-kw-non-template-sfinae.refs

struct B {
  int m;
  static int sm;
  enum { EV = 1 };
  typedef int TD;
  int plain(int);
  struct N {};
};
struct D : private B {
  using B::m;
};
struct E : B {};

template<class T> auto f_plain(T* p, int) -> decltype(p->template plain<int>(1)) { return 0; }
template<class T> long f_plain(T*, long) { return 0; }

template<class T> auto f_nest(T* p, int) -> decltype(p->template N<int>(1)) { return 0; }
template<class T> long f_nest(T*, long) { return 0; }

template<class T> auto f_data(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f_data(T*, long) { return 0; }

template<class T> auto f_static(T* p, int) -> decltype(p->template sm<int>(1)) { return 0; }
template<class T> long f_static(T*, long) { return 0; }

template<class T> auto f_enum(T* p, int) -> decltype(p->template EV<int>(1)) { return 0; }
template<class T> long f_enum(T*, long) { return 0; }

template<class T> auto f_typedef(T* p, int) -> decltype(p->template TD<int>(1)) { return 0; }
template<class T> long f_typedef(T*, long) { return 0; }

int use(D* d, E* e) {
  return f_plain(d, 0) + f_plain(e, 0)
       + f_nest(e, 0)
       + f_data(d, 0) + f_data(e, 0)
       + f_static(e, 0)
       + f_enum(e, 0)
       + f_typedef(e, 0);
}
