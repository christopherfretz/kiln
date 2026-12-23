// The programs of a defaulted secondary comparison (WP-5610), one per namespace.
// PRIMARY, SECONDARY and RESULT name the operators; GROUP the namespace.
// `run` returns who * 4 + (operands swapped ? 2 : 0) + the result, where
// who is the operator called: 1 a member, 2 a non-member of the class's
// namespace, 3 one only ordinary lookup finds, 4 a hidden friend, 5 a
// template, 6 one whose second parameter is by value, 7 one a
// using-declaration and 8 one a using-directive makes visible, 9 one of a
// base class. `in`, `out`, `friend`, `nonmem` say where the
// comparison is defaulted: in the class, outside it, as a friend in the
// class, as a friend outside it. `ct_`: a class template; `lc_`: a local
// class; `lct_`: a local class of a template.
namespace GROUP {
int who;
const void* first;
namespace out_ord {
namespace n { struct L; }
RESULT operator PRIMARY(const n::L& x, const n::L& y);
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
}
RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_tmplord {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_using {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using m::operator PRIMARY;
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 7; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_udir {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using namespace m;
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 8; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_ord {
namespace n { struct L; }
RESULT operator PRIMARY(const n::L& x, const n::L& y);
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
}
RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_tmplord {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_using {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using m::operator PRIMARY;
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 7; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_udir {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using namespace m;
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 8; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_out_ordtmpl {
namespace n { template <class T> struct L; }
template <class T> RESULT operator PRIMARY(const n::L<T>& x, const n::L<T>& y);
namespace n {
template <class T> struct L { T v; bool operator SECONDARY(const L&) const; };
template <class T> bool L<T>::operator SECONDARY(const L&) const = default;
}
template <class T> RESULT operator PRIMARY(const n::L<T>& x, const n::L<T>& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_out_ordnontmpl {
namespace n { template <class T> struct L; }
RESULT operator PRIMARY(const n::L<int>& x, const n::L<int>& y);
namespace n {
template <class T> struct L { T v; bool operator SECONDARY(const L&) const; };
template <class T> bool L<T>::operator SECONDARY(const L&) const = default;
}
RESULT operator PRIMARY(const n::L<int>& x, const n::L<int>& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
void check() {
  CHECK(out_ord, 3);
  CHECK(out_tmplord, 5);
  CHECK(out_using, 7);
  CHECK(out_udir, 8);
  CHECK(nonmem_ord, 3);
  CHECK(nonmem_tmplord, 5);
  CHECK(nonmem_using, 7);
  CHECK(nonmem_udir, 8);
  CHECK(ct_out_ordtmpl, 3);
  CHECK(ct_out_ordnontmpl, 3);
}
}
