// class-template-availability.cpp at clang 19, which has no diagnostic
// at a specialization's point of instantiation: only a template-id naming
// an already instantiated specialization reports its `availability`
// (and `TU<short> b` is accepted). WP-4306.
//@ expect: compile-ok
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ requires: clang<22
//@ diag: 20:1 warning "'TS<char>' is deprecated: first deprecated in Android 20"
//@ diag: 15:81 note "'TS<char>' has been explicitly marked deprecated here"
//@ diag: 23:1 warning "'TS<double>' is deprecated: first deprecated in Android 20"
//@ diag: 22:17 note "'TS<double>' has been explicitly marked deprecated here"
//@ diag: 36:1 warning "'TX<int>' is deprecated"
//@ diag: 35:29 note "'TX<int>' has been explicitly marked deprecated here"
template <class T> struct __attribute__((availability(android, deprecated=20))) TS { T t; };
template <class T> struct __attribute__((availability(android, unavailable))) TU { T t; };
TS<char> *p1;
TU<char> *p2;
TS<char> a1;
TS<char> a2;
struct D : TS<float> {};
template struct TS<double>;
TS<double> d1;
[[deprecated]] void dep() { TS<unsigned> x; }
TS<signed char> g();
template <class T> void tf() { TS<T> x; }
template void tf<bool>();
template <class T> struct TP { T t; };
template <class T> struct __attribute__((availability(android, deprecated=20))) TP<T*> { T t; };
TP<int*> tp1;
template <class T> struct __attribute__((availability(android, deprecated=20))) TQ { T t; };
template <class T> struct TQ<T*> { T t; };
TQ<int*> tq1;
TQ<int*> tq2;
template <class T> struct [[deprecated]] __attribute__((availability(android, unavailable))) TX { T t; };
TX<int> tx;
template <class T> struct __attribute__((availability(android, introduced=31, strict))) TJ { T t; };
TJ<int> tj;
template <class T> struct __attribute__((availability(android, introduced=31))) TI { T t; };
TI<int> ti;
using A = TS<wchar_t>;
A aa;
void use() {
  TU<short> b;
  auto c = TS<int>{};
  (void)sizeof(TS<long>);
}
