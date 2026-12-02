// [temp.pre]/4, [dcl.link] (WP-3958): explicit and partial specializations
// (function, class, variable, and member templates) inside `extern "C"` (both
// braced and single-declaration forms) must have C++ linkage; partial and
// explicit class template specializations do not also trigger -Wextern-c-compat,
// while explicit instantiations inside `extern "C"` are accepted.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 52:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 53:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 54:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 55:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 56:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 57:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 57:35 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 58:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 59:3 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 60:15 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 61:15 error "templates must have C++ linkage"
//@ diag: 51:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 64:12 error "templates must have C++ linkage"
//@ diag: 64:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 65:12 error "templates must have C++ linkage"
//@ diag: 65:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 66:12 error "templates must have C++ linkage"
//@ diag: 66:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 67:12 error "templates must have C++ linkage"
//@ diag: 67:1 note "extern \"C\" language linkage specification begins here"

template <class T> void k(T) {}
template <class T> void kf(T);
template <class T> struct KS {
  struct Inner;
  static int sm;
};
template <class T> int kv = 0;
template <class T> struct Outer {
  template <class U> struct B {};
  template <class U> void f(U);
};

extern "C" {
  template <> void k<long>(long);
  template <> struct KS<int> {};
  template <class T> struct KS<T*> {};
  template <> int kv<int> = 1;
  template <class T> int kv<T*> = 2;
  template <> void kf<int>(int) { struct Local {}; }
  template <> struct KS<int>::Inner {};
  template <> int KS<int>::sm = 1;
  template <> template <> struct Outer<int>::B<int> {};
  template <> template <class U> void Outer<int>::f(U);
}

extern "C" template <> void k<short>(short);
extern "C" template <> struct KS<short> {};
extern "C" template <class T> struct KS<const T> {};
extern "C" template <> int kv<short> = 3;

extern "C" {
  template void k<double>(double);
  template struct KS<double>;
  template int kv<double>;
}
extern "C" template void k<float>(float);
extern "C" template struct KS<float>;
extern "C" template int kv<float>;
