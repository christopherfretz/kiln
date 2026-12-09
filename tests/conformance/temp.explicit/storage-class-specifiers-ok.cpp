// [dcl.stc]/1, [temp.explicit]: positive controls for explicit instantiations
// without storage-class specifiers, `extern template` explicit instantiation
// declarations (`extern` before `template`), and `thread_local`.
//@ strict-diags
using size_t = decltype(sizeof(0));
struct Tag {};
struct Tag2 {};

template <class T> void h(T) {}
template <class T> int v = 0;
template <class T> thread_local int tv = 0;
template <class T> struct C {
  static int m;
  void f() {}
};
template <class T> int C<T>::m = 0;

template <class T> void operator delete(void *, T *) noexcept {}
template <class T> void *operator new(size_t, T *) noexcept { return nullptr; }
template <class T> void operator delete[](void *, T *) noexcept {}
template <class T> void *operator new[](size_t, T *) noexcept { return nullptr; }

extern template void h<int>(int);
extern template int v<int>;
extern template struct C<int>;
extern template void operator delete<Tag>(void *, Tag *) noexcept;
extern template void *operator new<Tag>(size_t, Tag *) noexcept;
extern template void operator delete[]<Tag>(void *, Tag *) noexcept;
extern template void *operator new[]<Tag>(size_t, Tag *) noexcept;
extern template int C<short>::m;
extern template void C<short>::f();

template void h<long>(long);
template int v<long>;
template struct C<long>;
template void operator delete<Tag2>(void *, Tag2 *) noexcept;
template void *operator new<Tag2>(size_t, Tag2 *) noexcept;
template void operator delete[]<Tag2>(void *, Tag2 *) noexcept;
template void *operator new[]<Tag2>(size_t, Tag2 *) noexcept;
template int C<unsigned>::m;
template void C<unsigned>::f();
template thread_local int tv<int>;
