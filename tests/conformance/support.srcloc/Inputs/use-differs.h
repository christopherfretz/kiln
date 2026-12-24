// The rows of use-differs-run.cpp and use-differs-19-run.cpp: places where
// kiln and clang take different places (docs/status/deviations.md).
#include <cstdio>
#include <source_location>
#include <typeinfo>
#line 5
#define ID(...) __VA_ARGS__
using SL = std::source_location;
struct P { unsigned l, c; };
constexpr P pos(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN()) { return {l, c}; }
constexpr P loc(SL s = SL::current()) { return {s.line(), s.column()}; }
constexpr P at(SL s) { return {s.line(), s.column()}; }
// An init-capture of a lambda in the initializer.
struct Capture { P p = [x = SL::current()] { return at(x); }(); };
struct CaptureMacro { P p = ID([x = SL::current()] { return at(x); }()  ); };
struct CaptureLoc { P p = [x = loc()] { return x; }(); };
struct CaptureLine { P p = [x = __builtin_LINE()] { return P{x, 0}; }(); };
struct CaptureCtor { P p = [x = SL::current()] { return at(x); }(); constexpr CaptureCtor(); };
constexpr P capture(P p = [x = SL::current()] { return at(x); }()) { return p; }
constexpr P capture_loc(P p = [x = loc()] { return x; }()) { return p; }
constexpr P capture_line(P p = [x = __builtin_LINE()] { return P{x, 0}; }()) { return p; }
// The lambda's body, its own default argument, and no lambda.
struct Body { P p = [] { return loc(); }(); };
struct Parameter { P p = [](SL x = SL::current()) { return at(x); }(); };
struct Plain { P p = P{SL::current().line(), SL::current().column()}; };
// Array elements that are the builtin itself.
struct Array { unsigned a[2] = { __builtin_LINE(), __builtin_COLUMN() }; };
struct LongArray { unsigned a[6] = { __builtin_LINE(), __builtin_COLUMN(), 1, 2, 3, 4 }; };
// A lambda's body in a class template's default member initializer.
template <class T> struct Template { P p = [] { return ID( pos()  ); }(); };
// A function object called in a macro in a template.
struct Fn {
  constexpr P operator()(SL s = SL::current()) const { return at(s); }
  constexpr P operator[](int, SL s = SL::current()) const { return at(s); }
} inline constexpr fn;
template <class T> constexpr P call() { return ID( fn()   ); }
template <class T> constexpr P subscript() { return ID( fn[0]   ); }

constexpr CaptureCtor::CaptureCtor() {}
static void row(const char *name, P k, P r) { std::printf("%s %u:%u %u:%u\n", name, k.l, k.c, r.l, r.c); }
// The constant and the run-time value of `v`, used on this row's line.
#define ROW(name, type, init, value) \
  { constexpr type k = init; type v = init; \
    constexpr P c = [](const type &v) { return value; }(k); row(#name, c, value); }
// The run-time value of a constexpr object, read from its storage.
#define STORED(name, type, value) \
  { static constexpr type k = type{}; static constexpr P c = value; const type *volatile q = &k; \
    [](const type &k) { row(#name, c, value); }(*q); }
// GNU compound literals of array type: outside a function each is one
// static object, so it has one value, that of the place it is written in.
// (Only a const one can be read in a constant expression.)
#line 200
struct Literal { P p = ((const P[1]){ loc() })[0]; };
struct LiteralBuiltin { P p = ((const P[2]){ { __builtin_LINE(), __builtin_COLUMN() }, {} })[0]; };
struct LiteralPointer { const P *p = (const P[1]){ loc() }; };
struct LiteralMutable { P p = ((P[1]){ loc() })[0]; };
template <class T> struct LiteralTemplate { P p = ((const P[1]){ loc() })[0]; };
constexpr P literal(const P *p = (const P[1]){ loc() }) { return p[0]; }
// A literal of class type, and an array in a class of a function: the use.
struct LiteralClass { P p = ((P){ SL::current().line(), SL::current().column() }); };
// An operator new called by a new-expression, without and with placement
// arguments.
alignas(8) static unsigned char memory[64];
struct Class_new {
  static inline P at_new, at_array;
  static void *operator new(decltype(sizeof 0), SL s = SL::current()) { at_new = at(s); return memory; }
  static void *operator new[](decltype(sizeof 0), SL s = SL::current()) { at_array = at(s); return memory; }
};
template <class T> static P new_in_template() { new Class_new; return Class_new::at_new; }
struct New {
  static inline P at_new, at_array;
  static void *operator new(decltype(sizeof 0), void *p, SL s = SL::current()) { at_new = at(s); return p; }
  static void *operator new[](decltype(sizeof 0), void *p, SL s = SL::current()) { at_array = at(s); return p; }
};
// The function object again, without a macro.
#line 230
template <class T> static P call_plain() { return fn(); }
template <class T> static P subscript_split() { return fn
  [0]; }
template <class T> static P subscript_variable() { P a = fn
  [0]; return a; }
// An array member that the list leaves out, in an initializer written
// directly in a default argument, and one element of it that it leaves out.
#line 240
struct In { P p = loc(); };
struct Elements { In v[2]; };
constexpr P left_out(P p = Elements{}.v[1].p) { return p; }
constexpr P left_out_list(Elements e = {}) { return e.v[1].p; }
constexpr P left_out_element(P p = Elements{{{}}}.v[1].p) { return p; }
struct LeftOut { P p = Elements{}.v[1].p; };
// The operand of typeid, a glvalue of polymorphic type.
struct Base { virtual ~Base() {} } static base;
struct Derived : Base {} static derived;
static Base &pick(P p) { return p.l < 300 ? base : static_cast<Base &>(derived); }
struct Type { bool use = typeid(pick(loc())) == typeid(Derived); };
static bool type(bool use = typeid(pick(loc())) == typeid(Derived)) { return use; }
static void place(const char *name, P p) { std::printf("%s %u:%u\n", name, p.l, p.c); }
static void literals_and_new() {
  struct Local { P p = ((const P[1]){ loc() })[0]; };
#line 300
  ROW(literal, Literal, Literal{}, v.p)
  ROW(literal builtin, LiteralBuiltin, LiteralBuiltin{}, v.p)
  place("literal pointer", LiteralPointer{}.p[0]);
  place("literal mutable", LiteralMutable{}.p);
  ROW(literal template, LiteralTemplate<int>, LiteralTemplate<int>{}, v.p)
  ROW(literal argument, P, literal(), v)
  ROW(literal class, LiteralClass, LiteralClass{}, v.p)
  ROW(literal local, Local, Local{}, v.p)
  new Class_new;                 place("new", Class_new::at_new);
  new Class_new{};               place("new list", Class_new::at_new);
  ID( new Class_new   );         place("new macro", Class_new::at_new);
  new Class_new[2];              place("new array", Class_new::at_array);
  ID( new Class_new[2]   );      place("new array macro", Class_new::at_array);
  place("new template", new_in_template<int>());
  new (memory) New;              place("placement", New::at_new);
  ID( new (memory) New   );      place("placement macro", New::at_new);
  new (memory) New[2];           place("placement array", New::at_array);
  ID( new (memory) New[2]   );   place("placement array macro", New::at_array);
  place("call without macro", call_plain<int>());
  place("split subscript", subscript_split<int>());
  place("split subscript variable", subscript_variable<int>());
  ROW(left out, P, left_out(), v)
  ROW(left out list, P, left_out_list(), v)
  ROW(left out element, P, left_out_element(), v)
  ROW(left out member, LeftOut, LeftOut{}, v.p)
  std::printf("typeid %d %d\n", Type{}.use, type());
}
#line 47
int main() {
  ROW(capture, Capture, ID( Capture{}  ), v.p)
  ROW(capture macro, CaptureMacro, CaptureMacro{}, v.p)
  ROW(capture loc, CaptureLoc, CaptureLoc{}, v.p)
  ROW(capture line, CaptureLine, CaptureLine{}, v.p)
  ROW(capture constructor, CaptureCtor, CaptureCtor(), v.p)
  ROW(capture argument, P, capture(), v)
  ROW(capture loc argument, P, capture_loc(), v)
  ROW(capture line argument, P, capture_line(), v)
  ROW(body, Body, Body{}, v.p)
  ROW(parameter, Parameter, Parameter{}, v.p)
  ROW(plain, Plain, Plain{}, v.p)
  ROW(array, Array, Array{}, (P{v.a[0], v.a[1]}))
  ROW(long array, LongArray, LongArray{}, (P{v.a[0], v.a[1]}))
  STORED(stored array, Array, (P{k.a[0], k.a[1]}))
  STORED(stored long array, LongArray, (P{k.a[0], k.a[1]}))
  ROW(template, Template<int>, Template<int>{}, v.p)
  ROW(call, P, call<int>(), v)
  ROW(subscript, P, subscript<int>(), v)
  literals_and_new();
}
