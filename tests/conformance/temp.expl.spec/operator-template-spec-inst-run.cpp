// [temp.expl.spec], [temp.explicit], [over.oper], [over.literal],
// [class.conv.fct] (WP-4845): explicit specializations and explicit
// instantiations of operator function templates — global and class-member
// `operator new`, `operator new[]`, `operator delete`, `operator delete[]`,
// `operator+`, `operator=`, `operator()`, `operator[]`, `operator->`,
// `operator<`, `operator<<`, `operator<=>`, literal operator templates
// (`operator""_u`), and conversion function templates (`operator T()`).
//@ expect: run
//@ std: c++20
//@ stdout: 21 11 22 12 23 13 24 14 201 101 202 102 203 103 204 104 205 105 206 106 207 107 208 108 209 109 210 110 211 111 212 112 99 1
#include <cstdio>

using size_t = decltype(sizeof(0));
struct Tag {};

static int g_del_log = 0;
static char g_buf[64];

// Global allocation / deallocation operator templates.
template <class T> void* operator new(size_t, Tag, T) { return &g_buf[11]; }
template <class T> void* operator new[](size_t, Tag, T) { return &g_buf[12]; }
template <class T> void operator delete(void*, Tag, T) noexcept { g_del_log = 13; }
template <class T> void operator delete[](void*, Tag, T) noexcept { g_del_log = 14; }

template <> void* operator new<int>(size_t, Tag, int) { return &g_buf[21]; }
template void* operator new<long>(size_t, Tag, long);
extern template void* operator new<short>(size_t, Tag, short);
template <> void* operator new<>(size_t, Tag, double) { return &g_buf[31]; }
template <> void* operator new(size_t, Tag, float) { return &g_buf[41]; }

template <> void* operator new[]<int>(size_t, Tag, int) { return &g_buf[22]; }
template void* operator new[]<long>(size_t, Tag, long);

template <> void operator delete<int>(void*, Tag, int) noexcept { g_del_log = 23; }
template void operator delete<long>(void*, Tag, long) noexcept;

template <> void operator delete[]<int>(void*, Tag, int) noexcept { g_del_log = 24; }
template void operator delete[]<long>(void*, Tag, long) noexcept;

struct A {
  int v = 0;
  template <class T> void* operator new(size_t, Tag, T) { return &g_buf[101 - 100]; }
  template <class T> void* operator new[](size_t, Tag, T) { return &g_buf[102 - 100]; }
  template <class T> void operator delete(void*, Tag, T) noexcept { g_del_log = 103; }
  template <class T> void operator delete[](void*, Tag, T) noexcept { g_del_log = 104; }

  template <class T> int operator+(T) const { return 105; }
  template <class T> A& operator=(T) { v = 106; return *this; }
  template <class T> int operator()(T) const { return 107; }
  template <class T> int operator[](T) const { return 108; }
  template <class T> const A* operator->() const { return this; }
  template <class T> int operator<(T) const { return 110; }
  template <class T> int operator<<(T) const { return 111; }
  template <class T> int operator<=>(T) const { return 112; }
  template <class T> operator T() const { return T(109); }
};

template <> void* A::operator new<int>(size_t, Tag, int) { return &g_buf[21]; }
template void* A::operator new<long>(size_t, Tag, long);
template <> void* A::operator new[]<int>(size_t, Tag, int) { return &g_buf[22]; }
template void* A::operator new[]<long>(size_t, Tag, long);
template <> void A::operator delete<int>(void*, Tag, int) noexcept { g_del_log = 203; }
template void A::operator delete<long>(void*, Tag, long) noexcept;
template <> void A::operator delete[]<int>(void*, Tag, int) noexcept { g_del_log = 204; }
template void A::operator delete[]<long>(void*, Tag, long) noexcept;

template <> int A::operator+<int>(int) const { return 205; }
template int A::operator+<long>(long) const;
template <> A& A::operator=<int>(int) { v = 206; return *this; }
template A& A::operator=<long>(long);
template <> int A::operator()<int>(int) const { return 207; }
template int A::operator()<long>(long) const;
template <> int A::operator[]<int>(int) const { return 208; }
template int A::operator[]<long>(long) const;
template <> const A* A::operator-><int>() const { return nullptr; }
template const A* A::operator-><long>() const;
template <> A::operator int() const { return 209; }
template A::operator long() const;
template <> int A::operator< <int>(int) const { return 210; }
template int A::operator< <long>(long) const;
template <> int A::operator<< <int>(int) const { return 211; }
template int A::operator<< <long>(long) const;
template <> int A::operator<=> <int>(int) const { return 212; }
template int A::operator<=> <long>(long) const;

// Non-deduced template parameter on member `operator=` coexisting with a
// non-template `operator=(int)`.
struct B {
  int v = 0;
  B& operator=(int x) { v = x + 10; return *this; }
  template <class U, class T> B& operator=(T x) { v = static_cast<int>(x) + 100; return *this; }
};
template <> B& B::operator=<Tag, int>(int x) { v = x + 200; return *this; }
template B& B::operator=<Tag, long>(long);

template <char... Cs> int operator""_u() { return static_cast<int>(sizeof...(Cs)); }
template <> int operator""_u<'a'>() { return 99; }
template int operator""_u<'b'>();

static int off(void* p) { return static_cast<int>(static_cast<char*>(p) - g_buf); }

int main() {
  int gn_i = off(::operator new<int>(1, Tag{}, 0));
  int gn_l = off(::operator new<long>(1, Tag{}, 0L));
  int gna_i = off(::operator new[]<int>(1, Tag{}, 0));
  int gna_l = off(::operator new[]<long>(1, Tag{}, 0L));
  ::operator delete<int>(nullptr, Tag{}, 0);
  int gd_i = g_del_log;
  ::operator delete<long>(nullptr, Tag{}, 0L);
  int gd_l = g_del_log;
  ::operator delete[]<int>(nullptr, Tag{}, 0);
  int gda_i = g_del_log;
  ::operator delete[]<long>(nullptr, Tag{}, 0L);
  int gda_l = g_del_log;

  int mn_i = off(A::operator new<int>(1, Tag{}, 0)) + 180;
  int mn_l = off(A::operator new<long>(1, Tag{}, 0L)) + 100;
  int mna_i = off(A::operator new[]<int>(1, Tag{}, 0)) + 180;
  int mna_l = off(A::operator new[]<long>(1, Tag{}, 0L)) + 100;
  A::operator delete<int>(nullptr, Tag{}, 0);
  int md_i = g_del_log;
  A::operator delete<long>(nullptr, Tag{}, 0L);
  int md_l = g_del_log;
  A::operator delete[]<int>(nullptr, Tag{}, 0);
  int mda_i = g_del_log;
  A::operator delete[]<long>(nullptr, Tag{}, 0L);
  int mda_l = g_del_log;

  A a;
  int mp_i = a + 0;
  int mp_l = a + 0L;
  a = 0;
  int me_i = a.v;
  a = 0L;
  int me_l = a.v;
  int mc_i = a(0);
  int mc_l = a(0L);
  int ms_i = a[0];
  int ms_l = a[0L];
  int mv_i = static_cast<int>(a);
  int mv_l = static_cast<int>(static_cast<long>(a));
  int mlt_i = a.operator< <int>(0);
  int mlt_l = a.operator< <long>(0L);
  int msh_i = a.operator<< <int>(0);
  int msh_l = a.operator<< <long>(0L);
  int msp_i = a.operator<=> <int>(0);
  int msp_l = a.operator<=> <long>(0L);
  int lit_a = operator""_u<'a'>();
  int lit_b = operator""_u<'b'>();

  // Also verify deduced/empty explicit specializations of global operator new,
  // `operator->`, and non-deduced member `operator=` alongside non-template `operator=`.
  if (off(::operator new(1, Tag{}, 0.0)) != 31) return 1;
  if (off(::operator new(1, Tag{}, 0.0f)) != 41) return 2;
  if (a.operator-><int>() != nullptr) return 3;
  if (a.operator-><long>() != &a) return 4;
  B b;
  b = 5;
  if (b.v != 15) return 5;
  b.operator=<Tag, int>(5);
  if (b.v != 205) return 6;
  b.operator=<Tag, long>(5L);
  if (b.v != 105) return 7;

  std::printf(
      "%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
      gn_i, gn_l, gna_i, gna_l, gd_i, gd_l, gda_i, gda_l,
      mn_i, mn_l, mna_i, mna_l, md_i, md_l, mda_i, mda_l,
      mp_i, mp_l, me_i, me_l, mc_i, mc_l, ms_i, ms_l,
      mv_i, mv_l, mlt_i, mlt_l, msh_i, msh_l, msp_i, msp_l,
      lit_a, lit_b);
  return 0;
}
