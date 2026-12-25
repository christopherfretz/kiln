//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang writes 'a::S' in the message
//@ diag: 21:39 error "'x' is a private member of 'S'"
//@ diag: 16:15 note "implicitly declared private here"
//@ diag: 22:45 error "'x' is a private member of 'S<int>'"
//@ diag: 19:34 note "implicitly declared private here"
// [class.friend]/11: the friend is a function of `a`, not the extern "C" one of
// its inline namespace, which gets no access. WP-6270.
namespace a {
inline namespace i { extern "C" void f() { int h(int); } extern "C" int h(int); }
template <class T> int k(T) { int h(int); return h(1); }
template int k(int);
int g() { int h(int); return h(1); }

class S { int x = 2; friend int h(int); };
}
namespace b { inline namespace i { extern "C" int h2(int); } int g() { int h2(int); return h2(1); }
template <class T> class S { int x = 2; friend int h2(int); }; template class S<int>; }

extern "C" int h(int) { return a::S().x; }
extern "C" int h2(int) { return b::S<int>().x; }
