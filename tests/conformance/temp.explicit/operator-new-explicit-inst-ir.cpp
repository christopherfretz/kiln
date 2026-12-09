// [temp.expl.spec], [temp.explicit], [over.oper], [over.literal] (WP-4845):
// explicit specializations and explicit instantiations of operator function
// templates (`operator new`, `operator new[]`, `operator delete`,
// `operator delete[]`, class-member `A::operator new` and `A::operator=`,
// and `operator""_u`) emit identical mangled definitions and linkage to clang.
//@ expect: ir
//@ std: c++20

using size_t = decltype(sizeof(0));
struct Tag {};
char g_pool[32];

template <class T> void* operator new(size_t, Tag, T) { return &g_pool[1]; }
template <class T> void* operator new[](size_t, Tag, T) { return &g_pool[2]; }
template <class T> void operator delete(void*, Tag, T) noexcept {}
template <class T> void operator delete[](void*, Tag, T) noexcept {}

template <> void* operator new<int>(size_t, Tag, int) { return &g_pool[3]; }
template void* operator new<long>(size_t, Tag, long);
template <> void* operator new[]<int>(size_t, Tag, int) { return &g_pool[4]; }
template void* operator new[]<long>(size_t, Tag, long);
template <> void operator delete<int>(void*, Tag, int) noexcept {}
template void operator delete<long>(void*, Tag, long) noexcept;
template <> void operator delete[]<int>(void*, Tag, int) noexcept {}
template void operator delete[]<long>(void*, Tag, long) noexcept;

struct A {
  int x;
  template <class T> void* operator new(size_t, Tag, T) { return &g_pool[5]; }
  template <class T> A& operator=(T v) { x = static_cast<int>(v); return *this; }
};

template <> void* A::operator new<int>(size_t, Tag, int) { return &g_pool[6]; }
template void* A::operator new<long>(size_t, Tag, long);
template <> A& A::operator=<int>(int v) { x = v + 1; return *this; }
template A& A::operator=<long>(long);

template <char... Cs> int operator""_u() { return static_cast<int>(sizeof...(Cs)); }
template <> int operator""_u<'a'>() { return 7; }
template int operator""_u<'b'>();
