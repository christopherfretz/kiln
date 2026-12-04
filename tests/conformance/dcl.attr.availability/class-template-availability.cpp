// An `availability` attribute of a class template is instantiated with
// the specialization's definition (clang `InstantiateClass`), not at the
// template-id (`CheckTemplateIdType` instantiates only `deprecated` and
// `unavailable`): a pointer to an unavailable specialization is fine. clang
// 22 diagnoses the specialization at its point of instantiation (the
// variable, the base specifier, the expression), unless the primary
// template's own `deprecated` already did at the template-id; a later
// template-id naming the instantiated specialization is a use. The
// attributes are the instantiated pattern's: a partial specialization's,
// not the primary template's. Context suppression, explicit
// instantiation and `strict` apply as for other declarations;
// class-template-availability-19.cpp is the clang 19 twin. WP-4306.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ requires: clang>=22
//@ diag: 46:10 warning "'TS<char>' is deprecated: first deprecated in Android 20"
//@ diag: 42:81 note "'TS<char>' has been explicitly marked deprecated here"
//@ diag: 47:1 warning "'TS<char>' is deprecated: first deprecated in Android 20"
//@ diag: 42:81 note "'TS<char>' has been explicitly marked deprecated here"
//@ diag: 48:12 warning "'TS<float>' is deprecated: first deprecated in Android 20"
//@ diag: 42:81 note "'TS<float>' has been explicitly marked deprecated here"
//@ diag: 50:1 warning "'TS<double>' is deprecated: first deprecated in Android 20"
//@ diag: 49:17 note "'TS<double>' has been explicitly marked deprecated here"
//@ diag: 53:38 warning "'TS<bool>' is deprecated: first deprecated in Android 20"
//@ diag: 54:15 note "in instantiation of function template specialization 'tf<bool>' requested here"
//@ diag: 42:81 note "'TS<bool>' has been explicitly marked deprecated here"
//@ diag: 57:10 warning "'TP<int *>' is deprecated: first deprecated in Android 20"
//@ diag: 56:81 note "'TP<int *>' has been explicitly marked deprecated here"
//@ diag: 63:1 warning "'TX<int>' is deprecated"
//@ diag: 62:29 note "'TX<int>' has been explicitly marked deprecated here"
//@ diag: 65:9 error "'TJ<int>' is unavailable: introduced in Android 31 android"
//@ diag: 64:89 note "'TJ<int>' has been explicitly marked unavailable here"
//@ diag: 69:3 warning "'TS<wchar_t>' is deprecated: first deprecated in Android 20"
//@ diag: 42:81 note "'TS<wchar_t>' has been explicitly marked deprecated here"
//@ diag: 71:13 error "'TU<short>' is unavailable: not available on Android"
//@ diag: 43:79 note "'TU<short>' has been explicitly marked unavailable here"
//@ diag: 72:12 warning "'TS<int>' is deprecated: first deprecated in Android 20"
//@ diag: 42:81 note "'TS<int>' has been explicitly marked deprecated here"
//@ diag: 73:9 warning "'TS<long>' is deprecated: first deprecated in Android 20"
//@ diag: 42:81 note "'TS<long>' has been explicitly marked deprecated here"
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
