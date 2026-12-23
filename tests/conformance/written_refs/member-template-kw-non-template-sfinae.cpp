// Failed written-reference rows for `p->template name<...>` on a concrete
// non-template member in SFINAE preserve both `found=` and `naming=` across
// member functions (single and overloaded, direct and using-declared), data
// members (direct, using-declared, anonymous union, and anonymous struct),
// static members, enumerators, typedefs, and nested classes (WP-5530).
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
  union {
    int anon;
  };
  struct {
    int s_anon;
  };
  int ov(int);
  int ov(long);
};
struct D : private B {
  using B::m;
};
struct E : B {
  using B::ov;
};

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

template<class T> auto f_anon(T* p, int) -> decltype(p->template anon<int>(1)) { return 0; }
template<class T> long f_anon(T*, long) { return 0; }

template<class T> auto f_sanon(T* p, int) -> decltype(p->template s_anon<int>(1)) { return 0; }
template<class T> long f_sanon(T*, long) { return 0; }

template<class T> auto f_ov(T* p, int) -> decltype(p->template ov<int>(1)) { return 0; }
template<class T> long f_ov(T*, long) { return 0; }

int use(B* b, D* d, E* e) {
  return f_plain(d, 0) + f_plain(e, 0)
       + f_nest(e, 0)
       + f_data(d, 0) + f_data(e, 0)
       + f_static(e, 0)
       + f_enum(e, 0)
       + f_typedef(e, 0)
       + f_anon(b, 0) + f_anon(d, 0) + b->anon
       + f_sanon(b, 0) + f_sanon(d, 0) + b->s_anon
       + f_ov(b, 0) + f_ov(e, 0);
}
