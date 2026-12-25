// [dcl.init.list]/3.9-10: a reference initialized from `{{x}}` in a template binds to a
// temporary for every kind of element `x`: a `std::nullptr_t` lvalue, whose value is no
// lvalue-to-rvalue conversion, and a bit-field, to which `const int &&r = {s.b};` cannot
// bind, but `{{s.b}}` can. kiln bound the first to `x` and refused the second (WP-6583).
//@ expect: run
//@ std: c++20
//@ args: -w
//@ stdout: null 0000 0000
//@ stdout: bit-field 1111 1111
extern "C" int printf(const char *, ...);
using N = decltype(nullptr);
struct Null { const N &r; };
struct NullR { N &&r; };
struct B { int b : 7; };
struct Field { const int &r; };
struct FieldR { int &&r; };
#define FORMS(T)                                                                    \
  T null_variable() { N n; const N &r = {{n}}; return &r == &n; }                   \
  T null_member() { N n; Null s{{{n}}}; return &s.r == &n; }                        \
  T null_rvalue() { N n; N &&r = {{n}}; return &r == &n; }                          \
  T null_rvalue_member() { N n; NullR s{{{n}}}; return &s.r == &n; }                \
  T field_variable() { B s{1}; const int &r = {{s.b}}; s.b = 2; return r; }         \
  T field_member() { B s{1}; Field a{{{s.b}}}; s.b = 2; return a.r; }               \
  T field_rvalue() { B s{1}; const int &&r = {{s.b}}; s.b = 2; return r; }          \
  T field_rvalue_member() { B s{1}; FieldR a{{{s.b}}}; s.b = 2; return a.r; }
namespace t { FORMS(template <class> int) }
namespace p { FORMS(int) }
int main() {
  printf("null %d%d%d%d %d%d%d%d\n", t::null_variable<int>(), t::null_member<int>(), t::null_rvalue<int>(),
         t::null_rvalue_member<int>(), p::null_variable(), p::null_member(), p::null_rvalue(), p::null_rvalue_member());
  printf("bit-field %d%d%d%d %d%d%d%d\n", t::field_variable<int>(), t::field_member<int>(), t::field_rvalue<int>(),
         t::field_rvalue_member<int>(), p::field_variable(), p::field_member(), p::field_rvalue(), p::field_rvalue_member());
}
