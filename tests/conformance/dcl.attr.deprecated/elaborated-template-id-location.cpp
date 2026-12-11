// [dcl.attr.deprecated]/4, [class.friend] (WP-4884):
// each elaborated template-id (dependent or non-dependent) records its own
// written location and diagnoses deprecation at that location rather than
// reusing another occurrence such as a base-specifier.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 104:30 warning "'TB<int>' is deprecated: tb"
//@ diag: 108:8 note "in instantiation of template class 'E<int>' requested here"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 105:17 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 106:25 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 104:30 warning "'TB<double>' is deprecated: tb"
//@ diag: 109:11 note "in instantiation of template class 'E<double>' requested here"
//@ diag: 94:28 note "'TB<double>' has been explicitly marked deprecated here"
//@ diag: 105:17 warning "'TB<double>' is deprecated: tb"
//@ diag: 94:28 note "'TB<double>' has been explicitly marked deprecated here"
//@ diag: 106:25 warning "'TB<double>' is deprecated: tb"
//@ diag: 94:28 note "'TB<double>' has been explicitly marked deprecated here"
//@ diag: 113:33 warning "'TB<int>' is deprecated: tb"
//@ diag: 130:11 note "in instantiation of template class 'Full<int>' requested here"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 114:3 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 115:10 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 116:3 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 117:10 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 118:11 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 119:18 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 120:17 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 121:19 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 122:26 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 123:24 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 124:14 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 126:9 warning "'TU<int>' is deprecated: tu"
//@ diag: 95:27 note "'TU<int>' has been explicitly marked deprecated here"
//@ diag: 127:17 warning "'TU<int>' is deprecated: tu"
//@ diag: 95:27 note "'TU<int>' has been explicitly marked deprecated here"
//@ diag: 128:24 warning "'TU<int>' is deprecated: tu"
//@ diag: 95:27 note "'TU<int>' has been explicitly marked deprecated here"
//@ diag: 135:10 warning "'TB<int>' is deprecated: tb"
//@ diag: 141:13 note "in instantiation of template class 'NoBase<int>' requested here"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 135:29 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 135:39 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 135:56 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 136:18 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 137:18 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 138:17 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 139:25 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 144:37 warning "'NTB<int>' is deprecated: ntb"
//@ diag: 148:11 note "in instantiation of template class 'Qual<int>' requested here"
//@ diag: 99:30 note "'NTB<int>' has been explicitly marked deprecated here"
//@ diag: 145:21 warning "'NTB<int>' is deprecated: ntb"
//@ diag: 99:30 note "'NTB<int>' has been explicitly marked deprecated here"
//@ diag: 146:29 warning "'NTB<int>' is deprecated: ntb"
//@ diag: 99:30 note "'NTB<int>' has been explicitly marked deprecated here"
//@ diag: 162:22 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 163:8 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 165:17 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 166:28 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 170:32 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 152:3 warning "'TB<int>' is deprecated: tb"
//@ diag: 159:18 note "in instantiation of function template specialization 'fn<int>' requested here"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 153:10 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 154:10 warning "'TB<int>' is deprecated: tb"
//@ diag: 94:28 note "'TB<int>' has been explicitly marked deprecated here"

template<class T> struct [[deprecated("tb")]] TB {};
template<class T> union [[deprecated("tu")]] TU { T v; };
template<class T> struct Box {};

namespace ns {
  template<class T> struct [[deprecated("ntb")]] NTB {};
}

// Base-specifier + elaborated member & friend parameters across multiple
// instantiations.
template<class T> struct E : TB<T> {
  void m(struct TB<T>*);
  friend void g2(struct TB<T>*);
};
E<int> ei;
E<double> ed;

// Base-specifier + fields, return types, plain and elaborated params/friends,
// using-aliases, template arguments, sizeof, and class/union keywords.
template<class T> struct Full : TB<T> {
  TB<T> f1;
  struct TB<T> f2;
  TB<T> r1();
  struct TB<T> r2();
  void m1(TB<T>*);
  void m2(struct TB<T>*);
  void m3(class TB<T>*);
  friend void fg1(TB<T>*);
  friend void fg2(struct TB<T>*);
  using Alias = struct TB<T>;
  Box<struct TB<T>> boxed;
  static constexpr unsigned sz = sizeof(struct TB<T>);
  union TU<T> ufield;
  void mu(union TU<T>*);
  friend void gu(union TU<T>*);
};
Full<int> fi;

// Multiple elaborated and plain occurrences in a single declaration and without
// any base-specifier.
template<class T> struct NoBase {
  struct TB<T> multi(struct TB<T>* a, TB<T>* b, struct TB<T>* c);
  void m1(struct TB<T>*);
  void m2(struct TB<T>*);
  friend struct TB<T>;
  friend void ng(struct TB<T>*);
};
NoBase<int> nbi;

// Qualified elaborated template-ids.
template<class T> struct Qual : ns::NTB<T> {
  void m(struct ns::NTB<T>*);
  friend void qg(struct ns::NTB<T>*);
};
Qual<int> qi;

// Function template body mixing plain and elaborated template-ids.
template<class T> void fn() {
  TB<T>* a = nullptr;
  struct TB<T>* b = nullptr;
  struct TB<T>* c = nullptr;
  (void)a;
  (void)b;
  (void)c;
}
void call_fn() { fn<int>(); }

// Non-dependent elaborated template-ids, including friend context suppression.
void nd_param(struct TB<int>*);
struct TB<int> nd_var;
struct NdFriends {
  friend struct TB<int>;
  friend void nd_fg(struct TB<int>*);
};
struct [[deprecated("d")]] NdDepOwner {
  friend struct TB<int>;
  friend void nd_fg_dep(struct TB<int>*);
};
