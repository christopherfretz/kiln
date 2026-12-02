// WP-4050: a constexpr function template is inline. Its instantiated
// default uses the specialization's ordinary lambda number (UlvE_).
template<class F> constexpr int g(F f) { return f(); }
template<class T> constexpr int h(T v, int x = g([] { return 8; })) {
  return x + v;
}
int use() { return h(1); }

// No inline numbering for the default of a non-inline function template.
template<class T> int plain(T v, int x = [] { return 3; }()) {
  return x + v;
}
int use_plain() { return plain(1); }

// Numbering does not make a closure of an internal owner externally visible.
template<class T> static inline int local(T v, int x = [] { return 5; }()) {
  return x + v;
}
int use_local() { return local(1); }

namespace { struct Local { operator int() const { return 4; } }; }
int use_local_arg() { return h(Local{}); }
