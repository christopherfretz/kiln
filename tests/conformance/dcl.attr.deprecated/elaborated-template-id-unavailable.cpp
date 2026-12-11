// [dcl.attr.deprecated]/4, [class.friend] (WP-4884):
// elaborated template-ids naming an unavailable class template specialization
// diagnose unavailability at each occurrence's own source location for both
// dependent (substituted) and non-dependent references.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:30 error "'TB<int>' is unavailable: tb"
//@ diag: 27:8 note "in instantiation of template class 'E<int>' requested here"
//@ diag: 21:61 note "'TB<int>' has been explicitly marked unavailable here"
//@ diag: 24:17 error "'TB<int>' is unavailable: tb"
//@ diag: 21:61 note "'TB<int>' has been explicitly marked unavailable here"
//@ diag: 25:25 error "'TB<int>' is unavailable: tb"
//@ diag: 21:61 note "'TB<int>' has been explicitly marked unavailable here"
//@ diag: 29:22 error "'TB<int>' is unavailable: tb"
//@ diag: 21:61 note "'TB<int>' has been explicitly marked unavailable here"
//@ diag: 31:17 error "'TB<int>' is unavailable: tb"
//@ diag: 21:61 note "'TB<int>' has been explicitly marked unavailable here"
//@ diag: 32:28 error "'TB<int>' is unavailable: tb"
//@ diag: 21:61 note "'TB<int>' has been explicitly marked unavailable here"

template<class T> struct __attribute__((unavailable("tb"))) TB {};

template<class T> struct E : TB<T> {
  void m(struct TB<T>*);
  friend void g2(struct TB<T>*);
};
E<int> ei;

void nd_param(struct TB<int>*);
struct NdFriends {
  friend struct TB<int>;
  friend void nd_fg(struct TB<int>*);
};
