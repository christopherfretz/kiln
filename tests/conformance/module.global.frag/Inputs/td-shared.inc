// Included with VALUE and CHECK(c) defined by the including file. Everything
// here is one entity in all of them.
inline int plain(int v) { CHECK(v); return VALUE; }
inline int with_default(int v = 7) { CHECK(v); return VALUE; }
template <class T> int tmpl(T v) { CHECK(v); return VALUE; }
template <class T = int> int tmpl_default(T v = 7) { CHECK(v); return VALUE; }
struct Class {
  int member(int v = 3);
  template <class T> int member_tmpl(T v);
  Class(int v);
  int value;
  friend int befriended(Class) { return VALUE; }
};
inline int Class::member(int v) { CHECK(v); return VALUE; }
template <class T> int Class::member_tmpl(T v) { CHECK(v); return VALUE; }
inline Class::Class(int v) : value(VALUE) { CHECK(v); }
template <class T> struct Tmpl {
  int member();
};
template <class T> int Tmpl<T>::member() { return VALUE; }
template <> inline int tmpl<char>(char v) { CHECK(v); return VALUE; }
template <class T> struct Guided {
  T value;
};
template <class T> Guided(T, int (*)[VALUE]) -> Guided<T>;
extern "C" inline int c_function(int v) { CHECK(v); return VALUE; }
extern "C" {
inline int c_block(int v) { CHECK(v); return VALUE; }
}
inline int local_static() { static int n = VALUE; return n; }
inline int local_class() {
  struct L {
    int n = VALUE;
  };
  return L().n;
}
inline int operator+(Class, int v) { CHECK(v); return VALUE; }
inline auto deduced(int v) { CHECK(v); return VALUE; }
constexpr int constant(int v) { return v + VALUE; }
namespace td_shared {
inline int nested(int v = 1) { CHECK(v); return VALUE; }
}
inline int all() {
  int sum = plain(1) + with_default() + tmpl(1) + tmpl_default() + tmpl('a');
  Class c(1);
  sum += c.member() + c.member_tmpl(1) + c.value + befriended(c) + (c + 1);
  sum += Tmpl<int>().member() + c_function(1) + c_block(1) + local_static() + local_class();
  return sum + deduced(1) + (constant(1) - 1) + td_shared::nested();
}
