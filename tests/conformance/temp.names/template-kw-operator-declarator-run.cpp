// [temp.names]/5, [temp.expl.spec], [temp.explicit], [over.oper], [over.literal]:
// after a declarator nested-name-specifier, `template` before an
// operator-function-id or literal-operator-id followed by `<...>` is accepted
// across single- and multi-token operators (`operator+`, `operator()`,
// `operator[]`, `operator< <...>`, `operator<< <...>`, `operator co_await`,
// `operator new`, `operator new[]`, `operator delete`, `operator delete[]`,
// and `operator""_x`).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 11 12 13 14 15 16 17 18 19 20 1 42
#include <cstdio>

using size_t = decltype(sizeof(0));
static char g_buf[32];
static int g_del = 0;

struct FriendHolder;

template <class T> struct D {
  template <class U> int operator+(U) const { return 11; }
  template <class U> int operator()(U) const { return 12; }
  template <class U> int operator[](U) const { return 13; }
  template <class U> int operator<(U) const { return 14; }
  template <class U> int operator<<(U) const { return 15; }
  template <class U> int operator co_await() const { return 16; }
  template <class U> static void* operator new(size_t, U) { return &g_buf[17]; }
  template <class U> static void* operator new[](size_t, U) { return &g_buf[18]; }
  template <class U> static void operator delete(void*, U) noexcept { g_del = 19; }
  template <class U> static void operator delete[](void*, U) noexcept { g_del = 20; }
  template <class U> int operator-(const FriendHolder&) const;
};

template int D<int>::template operator+<int>(int) const;
template int D<int>::template operator()<int>(int) const;
template int D<int>::template operator[]<int>(int) const;
template int D<int>::template operator< <int>(int) const;
template int D<int>::template operator<< <int>(int) const;
template int D<int>::template operator co_await<int>() const;
template void* D<int>::template operator new<int>(size_t, int);
template void* D<int>::template operator new[]<int>(size_t, int);
template void D<int>::template operator delete<int>(void*, int) noexcept;
template void D<int>::template operator delete[]<int>(void*, int) noexcept;

namespace N {
  template <char... Cs> int operator""_x() { return static_cast<int>(sizeof...(Cs)); }
}
template int N::template operator""_x<'a'>();

struct FriendHolder {
private:
  int secret = 42;
  friend int D<int>::template operator+<int>(int) const;
  friend int D<int>::template operator()<int>(int) const;
  friend int D<int>::template operator[]<int>(int) const;
  friend int D<int>::template operator< <int>(int) const;
  friend int D<int>::template operator<< <int>(int) const;
  friend int D<int>::template operator co_await<int>() const;
  friend void* D<int>::template operator new<int>(size_t, int);
  friend void* D<int>::template operator new[]<int>(size_t, int);
  friend void D<int>::template operator delete<int>(void*, int) noexcept;
  friend void D<int>::template operator delete[]<int>(void*, int) noexcept;
  friend int D<int>::template operator-<int>(const FriendHolder&) const;
  friend int N::template operator""_x<'a'>();
};

template <class T>
template <class U>
int D<T>::operator-(const FriendHolder& h) const {
  return h.secret;
}

static int off(void* p) { return static_cast<int>(static_cast<char*>(p) - g_buf); }

int main() {
  D<int> d;
  FriendHolder fh;
  int r1 = d.operator+<int>(0);
  int r2 = d.operator()<int>(0);
  int r3 = d.operator[]<int>(0);
  int r4 = d.operator< <int>(0);
  int r5 = d.operator<< <int>(0);
  int r6 = d.operator co_await<int>();
  int r7 = off(D<int>::operator new<int>(1, 0));
  int r8 = off(D<int>::operator new[]<int>(1, 0));
  D<int>::operator delete<int>(nullptr, 0);
  int r9 = g_del;
  D<int>::operator delete[]<int>(nullptr, 0);
  int r10 = g_del;
  int r11 = N::operator""_x<'a'>();
  int r12 = d.operator-<int>(fh);
  std::printf("%d %d %d %d %d %d %d %d %d %d %d %d\n",
              r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12);
  return 0;
}
