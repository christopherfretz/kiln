// The start-up and emission attributes written only on the definition of a
// class template's member function or static data member are the
// instantiation's (WP-4505): `llvm.global_ctors` / `llvm.global_dtors`,
// `llvm.used` / `llvm.compiler.used`, `section`, `weak`.
//@ expect: ir
//@ args: --target=x86_64-unknown-linux-gnu
template <class T> struct K {
  static void ctor();
  static void dtor();
  static void used_unreferenced();
  static void retained();
  static void in_section();
  __attribute__((section("first"))) static void in_two_sections();
  static void weak();
  static T used_data;
  static T section_data;
  static T weak_data;
};
template <class T> __attribute__((constructor(200))) void K<T>::ctor() {}
template <class T> __attribute__((destructor)) void K<T>::dtor() {}
template <class T> __attribute__((used)) void K<T>::used_unreferenced() {}
template <class T> __attribute__((used, retain)) void K<T>::retained() {}
template <class T> __attribute__((section("text_a"))) void K<T>::in_section() {}
template <class T> void K<T>::in_two_sections() {}
template <class T> __attribute__((weak)) void K<T>::weak() {}
template <class T> __attribute__((used)) T K<T>::used_data = 1;
template <class T> __attribute__((section("data_a"))) T K<T>::section_data = 2;
template <class T> __attribute__((weak)) T K<T>::weak_data = 3;
template struct K<int>;
K<char> complete;
int use() { return K<long>::used_data + K<long>::section_data + K<long>::weak_data; }
void call() { K<long>::in_section(); }

// The definition follows the class's instantiation: a static data member
// takes its attributes, a member function does not.
template <class T> struct L { static void f(); static T d; };
L<int> before;
template <class T> __attribute__((section("text_b"))) void L<T>::f() {}
template <class T> __attribute__((section("data_b"))) T L<T>::d = 4;
int late() { L<int>::f(); return L<int>::d; }
