// [dcl.init.list]/3.9 with [dcl.init.ref]/4 (CWG2352): `{q}` for a reference whose
// referee is similar to the type of `q` initializes the reference from `q`, as without
// braces: `const int *const &r = {q};` with `int *q` binds to `q`, not to a copy, so a
// later store to `q` is seen through `r` (WP-6525).
//@ expect: run
//@ std: c++20
//@ stdout: types 111111111111
//@ stdout: sources 1111111
//@ stdout: contexts 11111111111111
//@ stdout: templates 111111
//@ stdout: temporaries 111111111
extern "C" int printf(const char *, ...);
int k;
struct S { int a; int *p; };
void none() noexcept {}

// The referees.
int ptr2() { int *q = nullptr; const int *const &r = {q}; q = &k; return r == &k; }
int direct() { int *q = nullptr; const int *const &r{q}; q = &k; return r == &k; }
int volatile_level() { int *q = nullptr; volatile int *const &r = {q}; q = &k; return r == &k; }
int const_volatile_ref() { int *q = nullptr; const int *const volatile &r = {q}; q = &k; return r == &k; }
int ptr3() { int *p = &k, **q = nullptr; const int *const *const &r = {q}; q = &p; return r && *r == &k; }
int member_pointer() { int S::*q = nullptr; const int S::*const &r = {q}; q = &S::a; return r != nullptr; }
int array_pointer() { int a[3], (*q)[3] = nullptr; const int (*const &r)[3] = {q}; q = &a; return r != nullptr; }
int unknown_bound() { int a[3], (*q)[3] = nullptr; const int (*const &r)[] = {q}; q = &a; return r != nullptr; }
int array_of_pointers() { int *q[2] = {}; const int *const (&r)[2] = {q}; q[1] = &k; return r[1] == &k; }
int array_no_bound() { int q[2] = {}; const int (&r)[] = {q}; q[1] = 4; return r[1] == 4; }
int array() { int q[2] = {}; const int (&r)[2] = {q}; q[1] = 4; return r[1] == 4; }
int array_value(const int (&r)[2]) { return r[1]; }
int array_argument() { int q[2] = {0, 4}; return array_value({q}) == 4; }

// The element: any lvalue or xvalue.
int xvalue() { int *q = nullptr; const int *const &r = {static_cast<int *&&>(q)}; q = &k; return r == &k; }
int rvalue_ref() { int *q = nullptr; const int *const &&r = {static_cast<int *&&>(q)}; q = &k; return r == &k; }
int member() { S s = {}; const int *const &r = {s.p}; s.p = &k; return r == &k; }
int element() { int *a[2] = {}; const int *const &r = {a[1]}; a[1] = &k; return r == &k; }
int parens() { int *q = nullptr; const int *const &r = {(q)}; q = &k; return r == &k; }
int conditional() { int *q = nullptr, *p = nullptr; const int *const &r = {k == 0 ? q : p}; q = &k; return r == &k; }
int function() { void (&r)() = {none}; return r == none; }

// Where a reference is initialized from a list.
int *g;
const int *const &global = {g};
struct Static { static inline int *q; static inline const int *const &r = {q}; };
struct Init { const int *const &r; Init(int *&q) : r{q} {} };
struct Default { int *q = nullptr; const int *const &r{q}; };
struct Agg { const int *const &r; };
struct Ctor { const int *const *a; Ctor(const int *const &r) : a(&r) {} };
int same(const int *const &r, int **a) { return &r == a; }
int with_default(int **a, const int *const &r = {g}) { return &r == a; }
const int *const &back(int *&q) { return {q}; }
int is_global() { g = &k; return global == &k; }
int is_static() { Static::q = &k; return Static::r == &k; }
int is_static_local() { static int *q; static const int *const &r = {q}; q = &k; return r == &k; }
int is_init() { int *q = nullptr; Init s(q); q = &k; return s.r == &k; }
int is_default() { Default s; s.q = &k; return s.r == &k; }
int is_agg() { int *q = nullptr; Agg s{{q}}; q = &k; return s.r == &k; }
int is_designated() { int *q = nullptr; Agg s{.r = {q}}; q = &k; return s.r == &k; }
int is_new() { int *q = nullptr; Agg *s = new Agg{{q}}; q = &k; int v = s->r == &k; delete s; return v; }
int is_binding() { int *q = nullptr; Agg s{{q}}; auto &[r] = s; q = &k; return r == &k; }
int is_argument() { int *q = nullptr; return same({q}, &q); }
int is_default_argument() { return with_default(&g); }
int is_ctor() { int *q = nullptr; Ctor s({q}); return s.a == &q; }
int is_return() { int *q = nullptr; const int *const &r = back(q); q = &k; return &r == &q && r == &k; }
int is_lambda() {
  int *q = nullptr;
  auto l = [&]() -> const int *const & { return {q}; };
  return &l() == &q;
}

template <class T> int dependent() { T *q = nullptr, v; const T *const &r = {q}; q = &v; return r == &v; }
template <class T> int non_dependent() { int *q = nullptr; const int *const &r = {q}; q = &k; return r == &k; }
template <class T> const T *const &template_back(T *&q) { return {q}; }
template <class T> struct Member { T *q = nullptr; const T *const &r; Member() : r{q} {} };
template <class T> int argument() { T *q = nullptr; return same({q}, &q); }
int is_template_back() { int *q = nullptr; return &template_back(q) == &q; }
int is_member() { Member<int> m; m.q = &k; return m.r == &k; }
int is_generic() { return [](auto *q) { const int *const &r = {q}; q = &k; return r == &k; }(static_cast<int *>(nullptr)); }

// A temporary is right: types that are not similar, a prvalue, a bit-field, and a list
// in the list, which initializes a pointer of the referenced type.
struct B { int b; };
struct D : B {};
int to_void() { int *q = nullptr; const void *const &r = {q}; q = &k; return r == nullptr; }
int to_base() { D d, *q = nullptr; B *const &r = {q}; q = &d; return r == nullptr; }
int to_long() { int q = 0; const long &r = {q}; q = 1; return r == 0; }
int to_pointer() { void (*q)() noexcept = nullptr; void (*const &r)() = {q}; q = none; return r == nullptr; }
int bit_field() { struct { int a : 4; } s = {0}; const int &r = {s.a}; s.a = 1; return r == 0; }
int prvalue() { int v = 5; const int *const &r = {&v}; int w = 7; return *r == 5 && w == 7; }
int prvalue_rref() { int v = 5; const int *&&r = {&v}; int w = 7; return *r == 5 && w == 7; }
int nested() { int *q = nullptr; const int *const &r = {{q}}; q = &k; return r == nullptr; }
template <class T> int template_nested() { T *q = nullptr, v; const T *const &r = {{q}}; q = &v; return r == nullptr; }

int main() {
  printf("types %d%d%d%d%d%d%d%d%d%d%d%d\n", ptr2(), direct(), volatile_level(), const_volatile_ref(), ptr3(),
         member_pointer(), array_pointer(), unknown_bound(), array_of_pointers(), array_no_bound(), array(),
         array_argument());
  printf("sources %d%d%d%d%d%d%d\n", xvalue(), rvalue_ref(), member(), element(), parens(), conditional(),
         function());
  printf("contexts %d%d%d%d%d%d%d%d%d%d%d%d%d%d\n", is_global(), is_static(), is_static_local(), is_init(),
         is_default(), is_agg(), is_designated(), is_new(), is_binding(), is_argument(), is_default_argument(), is_ctor(), is_return(),
         is_lambda());
  printf("templates %d%d%d%d%d%d\n", dependent<int>(), non_dependent<int>(), is_template_back(), is_member(),
         argument<int>(), is_generic());
  printf("temporaries %d%d%d%d%d%d%d%d%d\n", to_void(), to_base(), to_long(), to_pointer(), bit_field(), prvalue(),
         prvalue_rref(), nested(), template_nested<int>());
}
