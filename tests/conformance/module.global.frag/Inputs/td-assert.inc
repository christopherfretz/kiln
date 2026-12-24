// Included with or without NDEBUG, with as many tokens in both. Every
// function here but `own` is one entity in both.
extern "C" [[noreturn]] void abort();
inline void unchecked() {}
#undef check
#ifdef NDEBUG
#define check(x) ((0) ? (void)0 : unchecked())
#else
#define check(x) ((x) ? (void)0 : abort())
#endif
inline int checked(int v = 3) { check(v); return v; }
template <class T = int> int checked_tmpl(T v = 3) { check(v); return v; }
inline int counted(int v) {
#ifndef NDEBUG
  static int calls = 0;
  ++calls;
#else
  long int calls = 0;
  ++calls;
#endif
  return v;
}
struct Checked {
  int value = 3;
  int get(int v = 0);
  friend int peek(Checked c) { int v = c.value; check(v); return v; }
};
inline int Checked::get(int v) { check(value); return value + v; }
template <> inline int checked_tmpl<char>(char v) { check(v); return v; }
extern "C" inline int checked_c(int v) { check(v); return v; }
static int own(int v = 3) { check(v); return v; }
inline int all() {
  Checked c;
  return checked() + checked_tmpl() + checked_tmpl(char(3)) + counted(3) + c.get() + peek(c) +
         checked_c(3) + own();
}
