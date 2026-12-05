// WP-4615: an explicit declaration looks up the unqualified name in its inline set.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 36:14 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 34:21 note "candidate found by name lookup is 'Vars::vt'"
//@ diag: 35:42 note "candidate found by name lookup is 'Vars::I::vt'"
//@ diag: 37:22 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 34:21 note "candidate found by name lookup is 'Vars::vt'"
//@ diag: 35:42 note "candidate found by name lookup is 'Vars::I::vt'"
//@ diag: 42:17 error "reference to 'C' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Classes::C'"
//@ diag: 41:47 note "candidate found by name lookup is 'Classes::I::C'"
//@ diag: 43:24 error "reference to 'C' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Classes::C'"
//@ diag: 41:47 note "candidate found by name lookup is 'Classes::I::C'"
//@ diag: 48:17 error "reference to 'key' is ambiguous"
//@ diag: 46:21 note "candidate found by name lookup is 'ClassAndFunction::key'"
//@ diag: 47:47 note "candidate found by name lookup is 'ClassAndFunction::I::key'"
//@ diag: 53:14 error "reference to 'key' is ambiguous" dup(clang)
//@ diag: 51:21 note "candidate found by name lookup is 'VarAndFunction::key'"
//@ diag: 52:42 note "candidate found by name lookup is 'VarAndFunction::I::key'"
//@ diag: 54:22 error "reference to 'key' is ambiguous"
//@ diag: 51:21 note "candidate found by name lookup is 'VarAndFunction::key'"
//@ diag: 52:42 note "candidate found by name lookup is 'VarAndFunction::I::key'"
//@ diag: 59:14 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 57:21 note "explicit instantiation candidate function 'OverloadSet::f<int>' template here [with T = int]"
//@ diag: 58:42 note "explicit instantiation candidate function 'OverloadSet::I::f<int>' template here [with T = int]"
//@ diag: 60:22 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 57:21 note "explicit instantiation candidate function 'OverloadSet::f<long>' template here [with T = long]"
//@ diag: 58:42 note "explicit instantiation candidate function 'OverloadSet::I::f<long>' template here [with T = long]"

namespace Vars {
template<class T> T vt = 1;
inline namespace I { template<class T> T vt = 2; }
template int vt<int>;
extern template long vt<long>;
}
namespace Classes {
template<class T> struct C {};
inline namespace I { template<class T> struct C {}; }
template struct C<int>;
extern template struct C<long>;
}
namespace ClassAndFunction {
template<class T> T key(T x) { return x; }
inline namespace I { template<class T> struct key {}; }
template struct key<int>;
}
namespace VarAndFunction {
template<class T> T key = 1;
inline namespace I { template<class T> T key(T x) { return x; } }
template int key<int>(int);
extern template long key(long);
}
namespace OverloadSet {
template<class T> T f(T x) { return x; }
inline namespace I { template<class T> T f(T x) { return x; } }
template int f<int>(int);
extern template long f(long);
}
