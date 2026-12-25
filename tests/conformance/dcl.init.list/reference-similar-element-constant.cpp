// reference-similar-element-run.cpp in constant expressions: a reference initialized
// from `{q}` names `q` itself, so it is a constant wherever `q` is a permitted result,
// and a member or a returned reference does not dangle (WP-6525).
//@ expect: compile-ok
//@ std: c++20
constexpr int k = 0;
struct S { int a; };
constexpr void none() noexcept {}

int *g;
constexpr const int *const &global = {g};
constinit const int *const &initialized{g};
static_assert(&global == &g);

constexpr int local() { int v = 0, *q = nullptr; const int *const &r = {q}; q = &v; return r == &v; }
constexpr int deeper() { int v = 0, *p = &v, **q = nullptr; const int *const *const &r = {q}; q = &p; return r && *r == &v; }
constexpr int member_pointer() { int S::*q = nullptr; const int S::*const &r = {q}; q = &S::a; return r != nullptr; }
constexpr int array() { int v = 0, *q[2] = {}; const int *const (&r)[2] = {q}; q[1] = &v; return r[1] == &v; }
constexpr int xvalue() { int v = 0, *q = nullptr; const int *const &&r = {static_cast<int *&&>(q)}; q = &v; return r == &v; }
constexpr int function() { void (&r)() = {none}; return r == none; }
static_assert(local() && deeper() && member_pointer() && array() && xvalue() && function());

constexpr const int *const &back(int *&q) { return {q}; }
template <class T> constexpr const T *const &template_back(T *&q) { return {q}; }
constexpr int same(const int *const &r, int **a) { return &r == a; }
struct Init { const int *const &r; constexpr Init(int *&q) : r{q} {} };
struct Default { int *q = nullptr; const int *const &r{q}; };
struct Agg { const int *const &r; };
constexpr int returned() { int *q = nullptr; return &back(q) == &q && &template_back(q) == &q; }
constexpr int lambda() { int *q = nullptr; auto l = [&]() -> const int *const & { return {q}; }; return &l() == &q; }
constexpr int argument() { int *q = nullptr; return same({q}, &q); }
constexpr int init() { int *q = nullptr; Init s(q); return &s.r == &q; }
constexpr int defaulted() { Default s; return &s.r == &s.q; }
constexpr int allocated() { int *q = nullptr; Agg *s = new Agg{{q}}; int v = &s->r == &q; delete s; return v; }
template <class T> constexpr int in_template() { int *q = nullptr; const int *const &r = {q}; return &r == &q; }
static_assert(returned() && lambda() && argument() && init() && defaulted() && allocated() && in_template<int>());

// A temporary is right.
constexpr int nested() { int v = 0, *q = nullptr; const int *const &r = {{q}}; q = &v; return r == nullptr; }
template <class T> constexpr int template_nested() { T v = 0, *q = nullptr; const T *const &r = {{q}}; q = &v; return r == nullptr; }
constexpr int to_void() { int v = 0, *q = nullptr; const void *const &r = {q}; q = &v; return r == nullptr; }
static_assert(nested() && template_nested<int>() && to_void());

// Not viable: an rvalue reference does not bind to the element, and no copy is made.
void take_pointer(const int *const &&);
void take_array(const int (&&)[2]);
template <class T> concept Pointer = requires(T &t) { take_pointer({t}); };
template <class T> concept Array = requires(T &t) { take_array({t}); };
template <class T> concept Moved = requires(T &t) { take_pointer({static_cast<T &&>(t)}); };
static_assert(!Pointer<int *> && !Array<int[2]> && Moved<int *>);
