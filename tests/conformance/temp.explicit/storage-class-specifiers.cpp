// [dcl.stc]/1, [temp.explicit]: an explicit instantiation cannot have a
// storage class (static, extern, register, mutable) on function templates,
// allocation/deallocation operator templates, variable templates, member
// functions, special members, or static data members (both `template` and
// `extern template` forms).
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 66:22 error "explicit instantiation cannot have a storage class"
//@ diag: 67:22 error "explicit instantiation cannot have a storage class"
//@ diag: 68:24 error "explicit instantiation cannot have a storage class"
//@ diag: 69:23 error "explicit instantiation cannot have a storage class"
//@ diag: 70:22 error "explicit instantiation cannot have a storage class"
//@ diag: 71:22 error "explicit instantiation cannot have a storage class"
//@ diag: 72:29 error "explicit instantiation cannot have a storage class"
//@ diag: 73:29 error "explicit instantiation cannot have a storage class"
//@ diag: 75:22 error "explicit instantiation cannot have a storage class"
//@ diag: 76:22 error "explicit instantiation cannot have a storage class"
//@ diag: 77:23 error "explicit instantiation cannot have a storage class"
//@ diag: 78:22 error "explicit instantiation cannot have a storage class"
//@ diag: 79:23 error "explicit instantiation cannot have a storage class"
//@ diag: 80:29 error "explicit instantiation cannot have a storage class"
//@ diag: 82:21 error "explicit instantiation cannot have a storage class"
//@ diag: 83:21 error "explicit instantiation cannot have a storage class"
//@ diag: 84:22 error "explicit instantiation cannot have a storage class"
//@ diag: 85:28 error "explicit instantiation cannot have a storage class"
//@ diag: 86:28 error "explicit instantiation cannot have a storage class"
//@ diag: 88:29 error "explicit instantiation cannot have a storage class"
//@ diag: 89:30 error "explicit instantiation cannot have a storage class"
//@ diag: 90:30 error "explicit instantiation cannot have a storage class"
//@ diag: 91:31 error "explicit instantiation cannot have a storage class"
//@ diag: 92:30 error "explicit instantiation cannot have a storage class"
//@ diag: 93:25 error "explicit instantiation cannot have a storage class"
//@ diag: 94:26 error "explicit instantiation cannot have a storage class"
//@ diag: 95:25 error "explicit instantiation cannot have a storage class"
//@ diag: 96:25 error "explicit instantiation cannot have a storage class"
//@ diag: 97:33 error "explicit instantiation cannot have a storage class"
//@ diag: 98:30 error "explicit instantiation cannot have a storage class"
//@ diag: 99:29 error "explicit instantiation cannot have a storage class"
using size_t = decltype(sizeof(0));
struct Tag {};
struct Tag2 {};
struct Tag3 {};

template <class T> void h(T) {}
template <class T> int v = 0;
template <class T> struct C {
  static int m;
  void f() {}
  static void sf() {}
  C() {}
  ~C() {}
  operator int() { return 0; }
  C &operator=(const C &) { return *this; }
  template <class U> void mf(U) {}
  template <class U> static int mv;
};
template <class T> int C<T>::m = 0;
template <class T> template <class U> int C<T>::mv = 0;

template <class T> void operator delete(void *, T *) noexcept {}
template <class T> void *operator new(size_t, T *) noexcept { return nullptr; }
template <class T> void operator delete[](void *, T *) noexcept {}
template <class T> void *operator new[](size_t, T *) noexcept { return nullptr; }

template static void h<int>(int);
template extern void h<long>(long);
template register void h<short>(short);
template mutable void h<char>(char);
template static void h(double);
template extern void h(float);
extern template static void h<unsigned>(unsigned);
extern template extern void h<unsigned long>(unsigned long);

template static void operator delete<Tag>(void *, Tag *) noexcept;
template extern void operator delete<Tag2>(void *, Tag2 *) noexcept;
template static void *operator new<Tag>(size_t, Tag *) noexcept;
template static void operator delete[]<Tag>(void *, Tag *) noexcept;
template static void *operator new[]<Tag>(size_t, Tag *) noexcept;
extern template static void operator delete<Tag3>(void *, Tag3 *) noexcept;

template static int v<int>;
template extern int v<long>;
template mutable int v<short>;
extern template static int v<char>;
extern template extern int v<unsigned>;

template static int C<int>::m;
template extern int C<long>::m;
template static void C<int>::f();
template extern void C<long>::f();
template static void C<int>::sf();
template static C<int>::C();
template extern C<long>::C();
template static C<int>::~C();
template static C<int>::operator int();
template static C<int> &C<int>::operator=(const C<int> &);
template static void C<int>::mf<double>(double);
template static int C<int>::mv<double>;
