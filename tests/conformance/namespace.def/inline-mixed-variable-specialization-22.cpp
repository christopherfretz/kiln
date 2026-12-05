// WP-4569: [temp.names], [temp.expl.spec] and [temp.spec.partial].
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ diag: 35:20 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 32:25 note "candidate found by name lookup is 'V1::vt'"
//@ diag: 33:49 note "candidate found by name lookup is 'V1::I::vt'"
//@ diag: 36:27 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 32:25 note "candidate found by name lookup is 'V1::vt'"
//@ diag: 33:49 note "candidate found by name lookup is 'V1::I::vt'"
//@ diag: 42:20 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 39:25 note "candidate found by name lookup is 'V2::vt'"
//@ diag: 40:46 note "candidate found by name lookup is 'V2::I::vt'"
//@ diag: 43:27 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 39:25 note "candidate found by name lookup is 'V2::vt'"
//@ diag: 40:46 note "candidate found by name lookup is 'V2::I::vt'"
//@ diag: 49:20 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 46:25 note "candidate found by name lookup is 'V4::vt'"
//@ diag: 47:46 note "candidate found by name lookup is 'V4::I::vt'"
//@ diag: 50:27 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 46:25 note "candidate found by name lookup is 'V4::vt'"
//@ diag: 47:46 note "candidate found by name lookup is 'V4::I::vt'"
//@ diag: 56:20 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 53:25 note "candidate found by name lookup is 'V5::vt'"
//@ diag: 54:28 note "candidate found by name lookup is 'V5::I::vt'"
//@ diag: 57:27 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 53:25 note "candidate found by name lookup is 'V5::vt'"
//@ diag: 54:28 note "candidate found by name lookup is 'V5::I::vt'"

namespace V1 {
  template<class T> int vt;
  inline namespace I { template<class T> struct vt; }
}
template<> int V1::vt<int> = 7;
template<class T> int V1::vt<T*> = 7;

namespace V2 {
  template<class T> int vt;
  inline namespace I { template<class T> int vt(T); }
}
template<> int V2::vt<int> = 7;
template<class T> int V2::vt<T*> = 7;

namespace V4 {
  template<class T> int vt(T);
  inline namespace I { template<class T> int vt; }
}
template<> int V4::vt<int> = 7;
template<class T> int V4::vt<T*> = 7;

namespace V5 {
  template<class T> int vt;
  inline namespace I { int vt; }
}
template<> int V5::vt<int> = 7;
template<class T> int V5::vt<T*> = 7;
