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
namespace in_member {
namespace n {
struct L { int v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_ns {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, const L& y);
struct L { int v; bool operator SECONDARY(const L&) const = default; };
RESULT operator PRIMARY(const L& x, const L& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_ord {
namespace n { struct L; }
RESULT operator PRIMARY(const n::L& x, const n::L& y);
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const = default; };
}
RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_hidden {
namespace n {
struct L { int v; friend RESULT operator PRIMARY(const L& x, const L& y) { who = 4; first = &x; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_tmpl {
namespace n {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
struct L { int v; bool operator SECONDARY(const L&) const = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_tmplord {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_rev {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, L y);
struct L { int v; bool operator SECONDARY(const L&) const = default; };
RESULT operator PRIMARY(const L& x, L y) { who = 6; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_using {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using m::operator PRIMARY;
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const = default; };
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 7; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace in_udir {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using namespace m;
namespace n {
struct L { int v; bool operator SECONDARY(const L&) const = default; };
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 8; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_member {
namespace n {
struct L { int v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_ns {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, const L& y);
struct L { int v; bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
RESULT operator PRIMARY(const L& x, const L& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_hidden {
namespace n {
struct L { int v; friend RESULT operator PRIMARY(const L& x, const L& y) { who = 4; first = &x; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_tmpl {
namespace n {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
struct L { int v; bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace out_rev {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, L y);
struct L { int v; bool operator SECONDARY(const L&) const; };
bool L::operator SECONDARY(const L&) const = default;
RESULT operator PRIMARY(const L& x, L y) { who = 6; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_member {
namespace n {
struct L { int v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  friend bool operator SECONDARY(const L&, const L&) = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_ns {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, const L& y);
struct L { int v; friend bool operator SECONDARY(const L&, const L&) = default; };
RESULT operator PRIMARY(const L& x, const L& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_ord {
namespace n { struct L; }
RESULT operator PRIMARY(const n::L& x, const n::L& y);
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&) = default; };
}
RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_hidden {
namespace n {
struct L { int v; friend RESULT operator PRIMARY(const L& x, const L& y) { who = 4; first = &x; return x.v PRIMARY y.v; }
  friend bool operator SECONDARY(const L&, const L&) = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_tmpl {
namespace n {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
struct L { int v; friend bool operator SECONDARY(const L&, const L&) = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_tmplord {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&) = default; };
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_rev {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, L y);
struct L { int v; friend bool operator SECONDARY(const L&, const L&) = default; };
RESULT operator PRIMARY(const L& x, L y) { who = 6; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_using {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using m::operator PRIMARY;
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&) = default; };
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 7; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace friend_udir {
namespace n { struct L; }
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y); }
using namespace m;
namespace n {
struct L { int v; friend bool operator SECONDARY(const L&, const L&) = default; };
}
namespace m { RESULT operator PRIMARY(const n::L& x, const n::L& y) { who = 8; first = &x; return x.v PRIMARY y.v; } }
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_member {
namespace n {
struct L { int v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_ns {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, const L& y);
struct L { int v; friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
RESULT operator PRIMARY(const L& x, const L& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_hidden {
namespace n {
struct L { int v; friend RESULT operator PRIMARY(const L& x, const L& y) { who = 4; first = &x; return x.v PRIMARY y.v; }
  friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_tmpl {
namespace n {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
struct L { int v; friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace nonmem_rev {
namespace n {
struct L; RESULT operator PRIMARY(const L& x, L y);
struct L { int v; friend bool operator SECONDARY(const L&, const L&); };
bool operator SECONDARY(const L&, const L&) = default;
RESULT operator PRIMARY(const L& x, L y) { who = 6; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_in_member {
namespace n {
template <class T> struct L { T v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const = default; };
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_in_hidden {
namespace n {
template <class T> struct L { T v; friend RESULT operator PRIMARY(const L& x, const L& y) { who = 4; first = &x; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const = default; };
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_in_nstmpl {
namespace n { template <class T> struct L; }
namespace n {
template <class T> RESULT operator PRIMARY(const L<T>& x, const L<T>& y);
template <class T> struct L { T v; bool operator SECONDARY(const L&) const = default; };
template <class T> RESULT operator PRIMARY(const L<T>& x, const L<T>& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_in_ordtmpl {
namespace n { template <class T> struct L; }
template <class T> RESULT operator PRIMARY(const n::L<T>& x, const n::L<T>& y);
namespace n {
template <class T> struct L { T v; bool operator SECONDARY(const L&) const = default; };
}
template <class T> RESULT operator PRIMARY(const n::L<T>& x, const n::L<T>& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_in_nsnontmpl {
namespace n { template <class T> struct L; }
namespace n {
RESULT operator PRIMARY(const L<int>& x, const L<int>& y);
template <class T> struct L { T v; bool operator SECONDARY(const L&) const = default; };
RESULT operator PRIMARY(const L<int>& x, const L<int>& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_in_ordnontmpl {
namespace n { template <class T> struct L; }
RESULT operator PRIMARY(const n::L<int>& x, const n::L<int>& y);
namespace n {
template <class T> struct L { T v; bool operator SECONDARY(const L&) const = default; };
}
RESULT operator PRIMARY(const n::L<int>& x, const n::L<int>& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_out_member {
namespace n {
template <class T> struct L { T v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const; };
template <class T> bool L<T>::operator SECONDARY(const L&) const = default;
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_out_hidden {
namespace n {
template <class T> struct L { T v; friend RESULT operator PRIMARY(const L& x, const L& y) { who = 4; first = &x; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const; };
template <class T> bool L<T>::operator SECONDARY(const L&) const = default;
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_out_nstmpl {
namespace n { template <class T> struct L; }
namespace n {
template <class T> RESULT operator PRIMARY(const L<T>& x, const L<T>& y);
template <class T> struct L { T v; bool operator SECONDARY(const L&) const; };
template <class T> bool L<T>::operator SECONDARY(const L&) const = default;
template <class T> RESULT operator PRIMARY(const L<T>& x, const L<T>& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_out_nsnontmpl {
namespace n { template <class T> struct L; }
namespace n {
RESULT operator PRIMARY(const L<int>& x, const L<int>& y);
template <class T> struct L { T v; bool operator SECONDARY(const L&) const; };
template <class T> bool L<T>::operator SECONDARY(const L&) const = default;
RESULT operator PRIMARY(const L<int>& x, const L<int>& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_friend_member {
namespace n {
template <class T> struct L { T v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  friend bool operator SECONDARY(const L&, const L&) = default; };
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_friend_hidden {
namespace n {
template <class T> struct L { T v; friend RESULT operator PRIMARY(const L& x, const L& y) { who = 4; first = &x; return x.v PRIMARY y.v; }
  friend bool operator SECONDARY(const L&, const L&) = default; };
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_friend_nstmpl {
namespace n { template <class T> struct L; }
namespace n {
template <class T> RESULT operator PRIMARY(const L<T>& x, const L<T>& y);
template <class T> struct L { T v; friend bool operator SECONDARY(const L&, const L&) = default; };
template <class T> RESULT operator PRIMARY(const L<T>& x, const L<T>& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_friend_ordtmpl {
namespace n { template <class T> struct L; }
template <class T> RESULT operator PRIMARY(const n::L<T>& x, const n::L<T>& y);
namespace n {
template <class T> struct L { T v; friend bool operator SECONDARY(const L&, const L&) = default; };
}
template <class T> RESULT operator PRIMARY(const n::L<T>& x, const n::L<T>& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_friend_nsnontmpl {
namespace n { template <class T> struct L; }
namespace n {
RESULT operator PRIMARY(const L<int>& x, const L<int>& y);
template <class T> struct L { T v; friend bool operator SECONDARY(const L&, const L&) = default; };
RESULT operator PRIMARY(const L<int>& x, const L<int>& y) { who = 2; first = &x; return x.v PRIMARY y.v; }
}
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace ct_friend_ordnontmpl {
namespace n { template <class T> struct L; }
RESULT operator PRIMARY(const n::L<int>& x, const n::L<int>& y);
namespace n {
template <class T> struct L { T v; friend bool operator SECONDARY(const L&, const L&) = default; };
}
RESULT operator PRIMARY(const n::L<int>& x, const n::L<int>& y) { who = 3; first = &x; return x.v PRIMARY y.v; }
int run() { n::L<int> a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
namespace lc_member {
int f() { struct L { int v; RESULT operator PRIMARY(const L& y) const { who = 1; first = this; const L& x = *this; return x.v PRIMARY y.v; }
  bool operator SECONDARY(const L&) const = default; }; L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
int run() { return f(); }
}
namespace lc_tmpl {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
int f() { struct L { int v; bool operator SECONDARY(const L&) const = default; }; L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
int run() { return f(); }
}
namespace lc_tmplord {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
namespace n { int f() { struct L { int v; bool operator SECONDARY(const L&) const = default; }; L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
}
int run() { return n::f(); }
}
namespace lc_base {
struct B { int v; };
RESULT operator PRIMARY(const B& x, const B& y) { who = 9; first = &x; return x.v PRIMARY y.v; }
int f() { struct L : B { bool operator SECONDARY(const L&) const = default; }; L a{{1}}, b{{2}}; bool r = a SECONDARY b; return who * 4 + r; }
int run() { return f(); }
}
namespace lct_tmpl {
template <class T> RESULT operator PRIMARY(const T& x, const T& y) { who = 5; first = &x; return x.v PRIMARY y.v; }
template <class T> int f() { struct L { T v; bool operator SECONDARY(const L&) const = default; }; L a{1}, b{2}; bool r = a SECONDARY b; return who * 4 + (first == &b ? 2 : 0) + r; }
int run() { return f<int>(); }
}
void check() {
  CHECK(in_member, 1);
  CHECK(in_ns, 2);
  CHECK(in_ord, 3);
  CHECK(in_hidden, 4);
  CHECK(in_tmpl, 5);
  CHECK(in_tmplord, 5);
  CHECK(in_rev, 6);
  CHECK(in_using, 7);
  CHECK(in_udir, 8);
  CHECK(out_member, 1);
  CHECK(out_ns, 2);
  CHECK(out_hidden, 4);
  CHECK(out_tmpl, 5);
  CHECK(out_rev, 6);
  CHECK(friend_member, 1);
  CHECK(friend_ns, 2);
  CHECK(friend_ord, 3);
  CHECK(friend_hidden, 4);
  CHECK(friend_tmpl, 5);
  CHECK(friend_tmplord, 5);
  CHECK(friend_rev, 6);
  CHECK(friend_using, 7);
  CHECK(friend_udir, 8);
  CHECK(nonmem_member, 1);
  CHECK(nonmem_ns, 2);
  CHECK(nonmem_hidden, 4);
  CHECK(nonmem_tmpl, 5);
  CHECK(nonmem_rev, 6);
  CHECK(ct_in_member, 1);
  CHECK(ct_in_hidden, 4);
  CHECK(ct_in_nstmpl, 2);
  CHECK(ct_in_ordtmpl, 3);
  CHECK(ct_in_nsnontmpl, 2);
  CHECK(ct_in_ordnontmpl, 3);
  CHECK(ct_out_member, 1);
  CHECK(ct_out_hidden, 4);
  CHECK(ct_out_nstmpl, 2);
  CHECK(ct_out_nsnontmpl, 2);
  CHECK(ct_friend_member, 1);
  CHECK(ct_friend_hidden, 4);
  CHECK(ct_friend_nstmpl, 2);
  CHECK(ct_friend_ordtmpl, 3);
  CHECK(ct_friend_nsnontmpl, 2);
  CHECK(ct_friend_ordnontmpl, 3);
  CHECK(lc_member, 1);
  CHECK(lc_tmpl, 5);
  CHECK(lc_tmplord, 5);
  CHECK(lc_base, 9);
  CHECK(lct_tmpl, 5);
}
}
