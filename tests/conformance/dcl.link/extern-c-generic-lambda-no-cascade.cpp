// [dcl.link]/6, [temp.inst]: an invalid non-dependent block-scope declaration
// in a generic lambda or template body aborts compound-statement substitution
// and marks the instantiated body invalid, so an undeduced `auto` return type
// is not defaulted to `void` and callers do not emit cascade type errors
// (WP-3927).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:38 error "conflicting types for 'ec'"
//@ diag: 17:30 note "previous declaration is here"
//@ diag: 25:38 error "conflicting types for 'ec2'"
//@ diag: 18:30 note "previous declaration is here"
//@ diag: 34:30 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 31:5 note "previous declaration is here"
//@ diag: 38:25 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 32:5 note "previous declaration is here"

namespace X { extern "C" int ec(int); }
namespace Y { extern "C" int ec2(int); }
extern "C" {
  inline int m(long v) {
    auto l = [](auto x) { extern int ec(long); return 0; };
    return l(v);
  }
  inline int m2(long v) {
    auto l = [](auto x) { extern int ec2(long); return 0; };
    int* p = l(v);
    return p == 0;
  }
}

int g1(int);
int g2(int);
int m3(long v) {
  auto l = [](auto x) { long g1(int); return 0; };
  return l(v);
}
template <class T> int m4(T v) {
  auto l = [v]() { long g2(int); return 0; };
  return l();
}
int r4 = m4(1);
